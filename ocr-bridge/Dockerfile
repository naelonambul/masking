FROM python:3.12-slim-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends libgl1 libglib2.0-0 libgomp1 \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY requirements.txt .
RUN pip install --no-cache-dir paddlepaddle-gpu==3.3.1 -i https://www.paddlepaddle.org.cn/packages/stable/cu126/ \
    && pip install --no-cache-dir -r requirements.txt

ENV PADDLE_PDX_CACHE_HOME=/cache/paddlex \
    OCR_BRIDGE_HOST=0.0.0.0 \
    OCR_BRIDGE_ALLOW_CONTAINER_NET=true

COPY ocr_bridge.py .
EXPOSE 8083
CMD ["python", "/app/ocr_bridge.py"]
