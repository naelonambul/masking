# masking

> [한국어 문서 (README.ko.md)](README.ko.md)

A personal, self-hosted Rust PII masking server that prepares sensitive documents for frontier AI models (ChatGPT, Claude, Gemini, etc.). Upload a document, mask personal and confidential entities using a local LLM plus modular regional detectors while preserving document logic and structure, and download an anonymized file for manual upload.

## Key capabilities

- **One-way local masking**: Original uploads and raw PII mappings are kept only in memory during processing and discarded immediately on completion or failure.
- **Hybrid detection (LLM + deterministic rules)**: Combines local LLM JSON span extraction with checksum/format-validated deterministic detectors across **12 global economic zones** (`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`) plus always-on `GLOBAL` (`EMAIL`, Luhn-validated `CARD`).
- **Consistent document-wide placeholders**: Repeated exact entities receive the same placeholder (`[PERSON_1]`, `[ORG_1]`, `[IBAN_1]`, etc.) across chunks, tables, sheets, slides, and embedded invoice XML so frontier models retain logical context.
- **17 document formats & 6 text encodings**: Plain/structured text (`.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.xml`, `.yaml`, plus `.log` as plain text; syntax-safe JSON/XML/CSV masking; `UTF-8` plus 5 legacy encodings: `CP949/EUC-KR`, `Shift_JIS`, `GB18030`, `Windows-1252`, `Windows-1256`), pure-Rust office/public/email containers (`.docx`, `.hwpx`, `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`, `.eml`), and isolated-worker digital `.pdf` / hybrid invoice `.pdf` normalized to `.md`.
- **Fail-closed security**: Loopback-only LLM endpoints by default (`ALLOW_REMOTE_LLM=true` required for remote URLs), ZIP/XML/cell/page extraction budgets, isolated PDF worker subprocess (`masking --extract-worker pdf`), anonymous non-executable download filenames (`masked-<id>.<ext>`), and zero PII logging.
- **Embedded Web UI**: Single binary with an English-first UI and `EN` / `한국어` toggle.

## Quick start

### 1. Local LLM (`llama.cpp`, Ollama, LM Studio, vLLM)

```sh
LLM_BASE_URL=http://127.0.0.1:11434/v1 \
LLM_MODEL=qwen2.5:14b \
cargo run
```

Open `http://127.0.0.1:8080` in your browser. If your local LLM runs on another machine on your LAN, forward it over SSH (for example `ssh -N -L 127.0.0.1:18081:127.0.0.1:8081 <host>`) and point `LLM_BASE_URL` at `http://127.0.0.1:18081/v1`.

### 2. OpenAI Responses API (testing / synthetic data only, explicit remote opt-in)

> **Test only**: Do not send real sensitive documents to a remote API; use synthetic test fixtures only.

```sh
ALLOW_REMOTE_LLM=true \
LLM_API_MODE=responses \
LLM_BASE_URL=https://api.openai.com/v1 \
LLM_MODEL=gpt-6-luna \
LLM_API_KEY="$OPENAI_API_KEY" \
cargo run
```

### 3. Docker Compose (server only or with local GPU OCR)

```sh
# Server only (publishes 127.0.0.1:8080; connects to host LLM on host.docker.internal)
docker compose up --build -d

# Full stack with internal GPU OCR bridge (PaddleOCR-VL-1.8-GGUF)
OCR_ENABLED=true OCR_MODELS_DIR=/path/to/PaddleOCR-VL-1.8-GGUF docker compose --profile ocr up --build -d

# Or run ocr-bridge standalone (native Python or ocr-bridge/compose.yml)
python ocr-bridge/ocr_bridge.py
```

## Configuration

| Variable | Default | Description |
|---|---|---|
| `MASKING_BIND_ADDR` | `127.0.0.1:8080` | HTTP server bind address (plain HTTP; pair non-loopback bind with TLS/Tailscale and `MASKING_ACCESS_TOKEN`) |
| `MASKING_ACCESS_TOKEN` | *(unset)* | Optional bearer / `X-Access-Token` secret required on `/api/*` |
| `LLM_BASE_URL` | `http://127.0.0.1:11434/v1` | OpenAI-compatible base URL (loopback-only unless `ALLOW_REMOTE_LLM=true`) |
| `ALLOW_REMOTE_LLM` | `false` | Explicitly opt in to non-loopback `LLM_BASE_URL` hosts |
| `ALLOW_CONTAINER_NET` | `false` | Opt in to Docker single-label service DNS and `host.docker.internal` for `LLM_BASE_URL`/`OCR_BASE_URL` |
| `LLM_MODEL` | `qwen2.5:14b` | Model identifier |
| `LLM_API_MODE` | `chat` | Wire mode: `chat` (`/chat/completions`) or `responses` (`/responses`) |
| `LLM_API_KEY` | *(unset)* | Optional API key for the LLM endpoint |
| `LLM_TIMEOUT_SECS` | `120` | Per-request timeout for LLM calls |
| `CHUNK_MAX_CHARS` | `3000` | Maximum base characters per chunk (+ up to 64-char overlap on each side) |
| `MAX_UPLOAD_BYTES` | `10485760` | Maximum upload size in bytes (10 MiB) |
| `MASKING_REGIONS` | `KR` | Comma-separated default economic-zone modules (`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`, or `none`; overridable per upload) |
| `JOB_TTL_SECS` | `1800` | Ephemeral in-memory retention of completed masked output |
| `MAX_CONCURRENT_JOBS` | `2` | Maximum concurrent masking jobs |
| `OCR_ENABLED` | `false` | Opt-in local OCR for `.png`/`.jpg`/`.webp` and scanned PDFs (≤ 20 pages, no attachments); requires loopback `OCR_BASE_URL` and `LLM_BASE_URL` |
| `OCR_BASE_URL` | `http://127.0.0.1:8083` | Loopback URL for `ocr-bridge/` |
| `OCR_TIMEOUT_SECS` | `600` | Timeout in seconds for local OCR bridge requests |

## Verification summary

- **Automated tests**: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (**107 tests**: 80 unit + 27 HTTP/subprocess integration), `scripts/policy.py`, `scripts/comment_ratchet.py`, and `scripts/tests` (66 tests) all pass.
- **Live local LLM verification**: Verified end-to-end across all **12 economic zones** using `llama.cpp` (`Muse-Glimmer-1.5-30B-UD-Q4_K_XL` + `DFlash-2` on an RTX 3090 24 GiB workstation over loopback SSH tunnel): **12/12 passed with 0 PII leaks** (`1.81s–4.13s` per document).
- **Live Responses API verification**: Verified end-to-end with `LLM_API_MODE=responses` (`gpt-6-luna` on `https://api.openai.com/v1`, `2s`, 0 PII leaks).

See [docs/verification-report.md](docs/verification-report.md) for full tables, caveats, and unverified paths.

## Documentation

- [Architecture & Security](docs/architecture.md)
- [Economic Zones & Supported Formats](docs/regions-and-formats.md)
- [Verification Report](docs/verification-report.md)
- [Product Intent](intent.md) · [Specification](spec.md) · [Decisions](DECISIONS.md)
- [Repository Rules](AGENTS.md) · [Host Setup](docs/host-setup.md) · [Review Guidance](REVIEW.md) · [Attribution](docs/attribution.md)
