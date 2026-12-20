import io
import json
import logging
import math
import os
import re
from contextlib import closing
from http.server import BaseHTTPRequestHandler, HTTPServer
from ipaddress import ip_address
from urllib.parse import urlsplit

os.environ["PADDLE_PDX_DISABLE_MODEL_SOURCE_CHECK"] = "True"
cache = r"C:\PaddleOCR\paddlex-cache" if os.name == "nt" else os.path.expanduser("~/.cache/paddlex")
os.environ.setdefault("PADDLE_PDX_CACHE_HOME", cache)

import numpy as np
import pypdfium2 as pdfium
from PIL import Image, ImageOps
from paddleocr import PaddleOCRVL

FORMATS = {"image/png": "PNG", "image/jpeg": "JPEG", "image/webp": "WEBP"}
ERRORS = {400: "Invalid request", 413: "Document too large", 415: "Unsupported format",
          422: "Invalid document", 502: "OCR failed"}
SCALE = 150 / 72
MAX_PIXELS = 16_000_000


class Rejected(Exception):
    pass


def predict(image):
    image = ImageOps.exif_transpose(image)
    image.thumbnail((2400, 2400), Image.Resampling.LANCZOS)
    bgr = np.asarray(image.convert("RGB"))[:, :, ::-1].copy()
    try:
        result, = pipeline.predict(bgr)
        text = result.markdown["markdown_texts"]
        if not isinstance(text, str) or not text.strip():
            raise ValueError
        return text
    except Exception:
        raise Rejected(502) from None


def extract(raw, mime):
    if mime in FORMATS:
        with Image.open(io.BytesIO(raw), formats=[FORMATS[mime]]) as image:
            if image.width * image.height > MAX_PIXELS:
                raise Rejected(413)
            if getattr(image, "is_animated", False):
                raise Rejected(422)
            return [predict(image)]
    pages = []
    with closing(pdfium.PdfDocument(raw)) as doc:
        count = len(doc)
        if count > 20:
            raise Rejected(413)
        if not count:
            raise Rejected(422)
        for index in range(count):
            with closing(doc[index]) as page:
                w, h = page.get_size()
                if math.ceil(w * SCALE) * math.ceil(h * SCALE) > MAX_PIXELS:
                    raise Rejected(413)
                with closing(page.render(scale=SCALE, draw_annots=False)) as bitmap, bitmap.to_pil() as image:
                    pages.append(predict(image))
    return pages


class Handler(BaseHTTPRequestHandler):
    timeout = 30

    def log_message(self, *args):
        pass

    def read_pages(self):
        lengths = self.headers.get_all("Content-Length", [])
        if (self.path != "/ocr" or "Transfer-Encoding" in self.headers
                or len(lengths) != 1 or not lengths[0].isdecimal()):
            raise Rejected(400)
        if len(lengths[0]) > 10:
            raise Rejected(413)
        size = int(lengths[0])
        if size > 10 * 1024 * 1024:
            raise Rejected(413)
        mime = self.headers.get_content_type()
        if mime not in FORMATS and mime != "application/pdf":
            raise Rejected(415)
        raw = self.rfile.read(size)
        if not size or len(raw) != size:
            raise Rejected(400)
        return extract(raw, mime)

    def do_POST(self):
        try:
            body = {"pages": self.read_pages()}
            status = 200
        except Rejected as exc:
            status = exc.args[0]
        except Image.DecompressionBombError:
            status = 413
        except Exception:
            status = 422
        if status != 200:
            body = {"error": ERRORS[status]}
        data = json.dumps(body, ensure_ascii=False).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


if __name__ == "__main__":
    container_net = os.getenv("OCR_BRIDGE_ALLOW_CONTAINER_NET") == "true"
    host = os.getenv("OCR_BRIDGE_HOST", "127.0.0.1")
    wildcard = container_net and host == "0.0.0.0"
    if not wildcard and host != "localhost" and not ip_address(host).is_loopback:
        raise ValueError("Loopback OCR bridge host required")
    port = int(os.getenv("OCR_BRIDGE_PORT", "8083"))
    url = os.getenv("OCR_VL_SERVER_URL", "http://127.0.0.1:8082/v1")
    endpoint = urlsplit(url)
    name = endpoint.hostname
    if endpoint.scheme not in ("http", "https") or not name or endpoint.username is not None:
        raise ValueError("Invalid OCR model URL")
    service = container_net and re.fullmatch(r"[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?", name)
    if not service and not ip_address(name).is_loopback:
        raise ValueError("Loopback or enabled container service required")
    layout_device = os.getenv("OCR_LAYOUT_DEVICE", "cpu").strip().lower()
    if layout_device == "gpu":
        layout_device = "gpu:0"
    if layout_device != "cpu" and not re.fullmatch(r"gpu:[0-9]+", layout_device):
        raise ValueError("OCR_LAYOUT_DEVICE must be cpu or gpu[:index]")
    os.environ["NO_PROXY"] = os.environ["no_proxy"] = "*"
    logging.disable(logging.CRITICAL)
    pipeline = PaddleOCRVL(
        pipeline_version="v1.8", vl_rec_backend="llama-cpp-server",
        vl_rec_server_url=url,
        vl_rec_api_model_name=os.getenv("OCR_VL_MODEL", "PaddleOCR-VL-1.8"),
        vl_rec_max_concurrency=1,
        device=layout_device,
    )
    HTTPServer((host, port), Handler).serve_forever()
