# masking

Personal, self-hosted Rust PII masking server powered by a local OpenAI-compatible LLM (Ollama, LM Studio, vLLM, llama-server, etc.) and deterministic Korean PII detectors. Upload text documents, mask sensitive information while preserving document logic and structure, and download the masked file for manual upload to frontier LLMs.

- **One-way masking only**: No original document or PII mapping is persisted on disk.
- **Hybrid detection**: Combines local LLM JSON span extraction with modular deterministic PII detectors (`GLOBAL` email/card + 12 selectable economic-zone modules: `KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`) and consistent document-wide placeholders (`[PERSON_1]`, `[PHONE_1]`, etc.).
- **Multi-format & multilingual encodings**: Supports plain/structured text (`.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.xml`, `.yaml`, `.log` with syntax-safe JSON/XML/CSV masking and UTF-8 / `CP949` / `Shift_JIS` / `GB18030` / `Windows-1252` / `Windows-1256`), pure-Rust office/public/email containers (`.docx`, `.hwpx`, `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`, `.eml`), and isolated-worker digital `.pdf` / hybrid `PDF/A-3` (Factur-X, ZUGFeRD, ZATCA) normalized to `.md` with hidden metadata stripped.
- **Embedded Web UI**: English-first interface with built-in Korean (`EN` / `한국어`) toggle.

## Quick start

```sh
# Example with Ollama running locally
LLM_BASE_URL=http://127.0.0.1:11434/v1 \
LLM_MODEL=qwen2.5:14b \
cargo run
```

Open `http://127.0.0.1:8080` in your browser.

## Configuration

| Variable | Default | Description |
|---|---|---|
| `MASKING_BIND_ADDR` | `127.0.0.1:8080` | HTTP server bind address (plain HTTP; pair non-loopback bind with TLS/Tailscale and `MASKING_ACCESS_TOKEN`) |
| `MASKING_ACCESS_TOKEN` | *(unset)* | Optional bearer / `X-Access-Token` secret required on `/api/*` |
| `LLM_BASE_URL` | `http://127.0.0.1:11434/v1` | OpenAI-compatible local LLM base URL (loopback-only unless `ALLOW_REMOTE_LLM=true`) |
| `ALLOW_REMOTE_LLM` | `false` | Explicitly opt in to non-loopback `LLM_BASE_URL` hosts |
| `LLM_MODEL` | `qwen2.5:14b` | Local model identifier |
| `LLM_API_KEY` | *(unset)* | Optional API key for the local LLM endpoint |
| `LLM_TIMEOUT_SECS` | `120` | Per-request timeout for local LLM calls |
| `CHUNK_MAX_CHARS` | `3000` | Maximum characters per masking chunk |
| `MAX_UPLOAD_BYTES` | `10485760` | Maximum upload size in bytes (10 MiB) |
| `MASKING_REGIONS` | `KR` | Comma-separated default economic-zone detector modules (`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`, or `none`; overridable per upload) |
| `JOB_TTL_SECS` | `1800` | Ephemeral in-memory retention of completed masked output |
| `MAX_CONCURRENT_JOBS` | `2` | Maximum concurrent masking jobs |

## Verification & repository guardrails

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
python3 scripts/policy.py
python3 scripts/comment_ratchet.py --base "$BASE"
python3 -m unittest discover -s scripts/tests -p 'test_*.py'
```

See [intent.md](intent.md), [spec.md](spec.md), [DECISIONS.md](DECISIONS.md), [AGENTS.md](AGENTS.md), [host setup](docs/host-setup.md), [review guidance](REVIEW.md), and [attribution](docs/attribution.md).
