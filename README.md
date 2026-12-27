# masking

> [한국어 문서 (README.ko.md)](README.ko.md)

A personal, local-first Rust PII masking CLI and Agent Skill (`skills/masking/SKILL.md`) that prepares sensitive documents for frontier AI models or downstream agent workflows. Mask personal and confidential entities using a local OpenAI-compatible LLM plus modular regional detectors while preserving document logic and structure, or extract readable UTF-8 text/Markdown offline from 17 document formats.

## Key capabilities

- **One-way local masking CLI**: Reads an input file into memory, masks PII, and writes a new non-overwriting output file (`<stem>.masked.<ext>` by default). Raw PII mappings are discarded immediately on exit and never logged.
- **Hybrid detection (LLM + deterministic rules)**: Combines local LLM JSON span extraction with checksum/format-validated deterministic detectors across **12 global economic zones** (`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`) plus always-on `GLOBAL` (`EMAIL`, Luhn-validated `CARD`).
- **Consistent document-wide placeholders**: Repeated exact entities (including eligible parenthetical Latin-script `PERSON` aliases) receive the same placeholder (`[PERSON_1]`, `[ORG_1]`, `[IBAN_1]`, etc.) across chunks, tables, sheets, slides, and embedded invoice XML.
- **17 document formats & 6 text encodings**: Plain/structured text (`.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.xml`, `.yaml`, plus `.log` as plain text; syntax-safe JSON/XML/CSV masking; `UTF-8` plus `CP949/EUC-KR`, `Shift_JIS`, `GB18030`, `Windows-1252`, `Windows-1256`), pure-Rust office/public/email containers (`.docx`, `.hwpx`, `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`, `.eml`), and isolated-worker digital `.pdf` / hybrid invoice `.pdf` normalized to `.md`.
- **Offline multi-format extraction**: `masking extract` reuses the exact same 17-format + 6-encoding + isolated PDF worker pipeline with zero LLM calls.
- **Fail-closed security**: Loopback-only LLM endpoints by default (`--allow-remote-llm` / `ALLOW_REMOTE_LLM=true` for remote hosts; `--allow-container-net` / `ALLOW_CONTAINER_NET=true` for Docker single-label DNS / `host.docker.internal`), ZIP/XML/cell/page extraction budgets, isolated PDF worker subprocess (`masking --extract-worker pdf`), `create_new` non-clobber writes (`0o600`, staged rename on `--overwrite`), and `--json` metadata summaries omitting document text and detected PII spans (`output_path` reflects the chosen filename).
- **Agent Skill ready**: Ships with a standard [Agent Skill (`skills/masking/SKILL.md`)](skills/masking/SKILL.md) for Pi, Codex, and other `SKILL.md`-compatible agents.

## Quick start

### 1. Build and run with a local LLM (`llama.cpp`, Ollama, LM Studio, vLLM)

```sh
cargo build --release --locked

LLM_BASE_URL=http://127.0.0.1:11434/v1 \
LLM_MODEL=qwen2.5:14b \
./target/release/masking mask ./contract.hwpx --regions KR --json
```

This writes `./contract.masked.md` (failing safely if it already exists unless `--overwrite` is passed) and prints a JSON metadata summary (`input_format`, `output_format`, `encoding`, `output_path`, `counts`, `total_masked`, `chunks`) without document contents or detected PII values.

### 2. Offline extraction and discovery commands

```sh
# Extract text/Markdown from DOCX/HWPX/XLSX/PDF/CP949 with no LLM call
masking extract ./contract.hwpx -o ./contract.md --json

# List supported formats, encodings, and regional detectors
masking formats --json
masking regions --json
```

### 3. OpenAI Responses API (testing / synthetic data only)

> **Test only**: Do not send real sensitive documents to a remote API; use synthetic test fixtures only.

```sh
LLM_API_KEY="$OPENAI_API_KEY" \
masking mask ./sample.txt \
  --allow-remote-llm \
  --api-mode responses \
  --base-url https://api.openai.com/v1 \
  --model gpt-6-luna \
  --json
```

### 4. Container build (CLI image)

```sh
docker build -t masking:local .
docker run --rm -v "$PWD:/work" -e LLM_BASE_URL=http://host.docker.internal:11434/v1 \
  masking:local mask /work/sample.txt --allow-container-net --json
```

## Configuration

CLI flags (`--regions`, `--model`, `--base-url`, `--api-mode`, `--allow-remote-llm`, `--allow-container-net`, `--ocr`, `--ocr-base-url`) override environment defaults; `--encoding` is a CLI-only flag (default `auto`). API keys are read only from environment variables (`LLM_API_KEY` or `LLM_API_KEY_FILE`), never CLI arguments.

| Variable | Default | Description |
|---|---|---|
| `LLM_BASE_URL` | `http://127.0.0.1:11434/v1` | OpenAI-compatible base URL (loopback-only unless `ALLOW_REMOTE_LLM=true` or `ALLOW_CONTAINER_NET=true`) |
| `ALLOW_REMOTE_LLM` | `false` | Explicitly opt in to non-loopback `LLM_BASE_URL` hosts (ignored while `OCR_ENABLED=true`) |
| `ALLOW_CONTAINER_NET` | `false` | Opt in to Docker single-label service DNS and `host.docker.internal` |
| `LLM_MODEL` | `qwen2.5:14b` | Model identifier |
| `LLM_API_MODE` | `chat` | Wire mode: `chat` (`/chat/completions`) or `responses` (`/responses`) |
| `LLM_API_KEY` | *(unset)* | Optional Bearer API key for the LLM endpoint |
| `LLM_API_KEY_FILE` | *(unset)* | Optional path to a file containing the LLM Bearer API key |
| `LLM_TIMEOUT_SECS` | `120` | Per-request timeout for LLM calls |
| `CHUNK_MAX_CHARS` | `3000` | Maximum base characters per chunk (+ up to 64-char overlap on each side) |
| `MAX_INPUT_BYTES` | `10485760` | Maximum input file size in bytes (10 MiB; falls back to `MAX_UPLOAD_BYTES`) |
| `MASKING_REGIONS` | `KR` | Default economic-zone modules (`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`, `all`, or `none`) |
| `PDF_WORKER_TIMEOUT_SECS` | `15` | Wall-clock timeout for the isolated PDF extraction subprocess |
| `OCR_ENABLED` | `false` | Opt-in local OCR for `.png`/`.jpg`/`.webp` and scanned PDFs (≤ 20 pages, no attachments) |
| `OCR_BASE_URL` | `http://127.0.0.1:8083` | Local URL for `ocr-bridge/` (loopback, or container DNS with `ALLOW_CONTAINER_NET=true`) |
| `OCR_TIMEOUT_SECS` | `600` | Timeout in seconds for local OCR bridge requests |

## Verification summary

- **Automated tests**: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (**92 tests**: 77 unit + 15 CLI/subprocess integration), `scripts/policy.py`, `scripts/comment_ratchet.py`, and `scripts/tests` (66 tests) all pass.
- **Live local LLM verification**: Verified end-to-end across all **12 economic zones** using `llama.cpp` (`Muse-Glimmer-1.5-30B-UD-Q4_K_XL` + `DFlash-2` on an RTX 3090 24 GiB workstation): **12/12 passed with 0 PII leaks** (`1.81s–4.13s` per document).

See [docs/verification-report.md](docs/verification-report.md) for full details and caveats.

## Documentation

- [Agent Skill (`skills/masking/SKILL.md`)](skills/masking/SKILL.md)
- [Architecture & Security](docs/architecture.md)
- [Economic Zones & Supported Formats](docs/regions-and-formats.md)
- [Verification Report](docs/verification-report.md)
- [Product Intent](intent.md) · [Specification](spec.md) · [Decisions](DECISIONS.md)
- [Repository Rules](AGENTS.md) · [Host Setup](docs/host-setup.md) · [Review Guidance](REVIEW.md) · [Attribution](docs/attribution.md)
