# masking

> [한국어 문서 (README.ko.md)](README.ko.md)

A 100% offline, zero-network Rust CLI and Agent Skill (`skills/masking/SKILL.md`) for one-way PII masking and 17-format document extraction. Designed to be called directly by humans or local AI agents (such as Pi): extract readable UTF-8 text/Markdown offline, detect structured PII deterministically across 12 economic zones, and merge optional agent-supplied contextual entities (`--spans` / `--spans-stdin`) into consistent document-wide placeholders.

## Key capabilities

- **Pure offline, zero-network binary**: No HTTP server, no LLM client, no network libraries, no API keys, and no external endpoints. Runs cleanly under `docker run --network none`.
- **12 economic-zone deterministic detectors + `GLOBAL`**: Always-on `EMAIL` and Luhn-validated `CARD`, plus selectable checksum/format-validated regional modules (`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`).
- **Agent-assisted contextual masking (`--spans` / `--spans-stdin`)**: Accepts contextual entities (`PERSON`, `ORG`, `ADDRESS`, etc.) from a local agent as JSON (`{"spans":[{"text":"...","category":"..."}]}` or bare array, up to 4 MiB) and merges them deterministically with built-in rules using one document-wide `EntityRegistry` (`[PERSON_1]`, `[ORG_1]`, `[RRN_1]`, etc.) and eligible parenthetical Latin-script `PERSON` alias propagation.
- **17 document formats & 6 text encodings**:
  - Plain & structured text: `.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.xml`, `.yaml` (`.log` as plain text; syntax-safe JSON/XML/CSV/TSV masking; `UTF-8` plus `CP949/EUC-KR`, `Shift_JIS`, `GB18030`, `Windows-1252`, `Windows-1256`).
  - Pure-Rust office, public-sector & email containers: `.docx`, `.hwpx`, `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`, `.eml` → normalized UTF-8 `.md`.
  - Isolated-worker digital `.pdf` & hybrid `PDF/A-3` e-invoice `.pdf` → normalized UTF-8 `.md`.
- **Fail-closed safety**: ZIP/XML/cell/page extraction budgets, isolated PDF worker subprocess (`masking --extract-worker pdf` with `env_clear()` and 15s default timeout), `create_new` non-clobber output (`0o600`, staged rename on `--overwrite`), and `--json` metadata summaries omitting document text and detected PII spans (`output_path` reflects the chosen path).
- **Agent Skill ready**: Ships with a standard [Agent Skill (`skills/masking/SKILL.md`)](skills/masking/SKILL.md) for Pi and other `SKILL.md`-compatible local agents.

## Quick start

### 1. Build

```sh
cargo build --release --locked
```

### 2. Mask a document (deterministic rules only)

```sh
./target/release/masking mask ./contract.hwpx --regions KR --json
```

Writes `./contract.masked.md` without overwriting existing files and prints a JSON metadata summary (`input_format`, `output_format`, `encoding`, `output_path`, `counts`, `total_masked`).

### 3. Mask with contextual spans from a local agent (`--spans-stdin` / `--spans`)

```sh
# Step 1: extract readable UTF-8 Markdown offline
./target/release/masking extract ./contract.hwpx

# Step 2: pass contextual entities identified by your local agent
./target/release/masking mask ./contract.hwpx --regions KR --spans-stdin --json <<'EOF'
{"spans":[{"text":"홍길동","category":"PERSON"},{"text":"테스트주식회사","category":"ORG"}]}
EOF
```

### 4. Offline extraction & discovery commands

```sh
# Extract text/Markdown from DOCX/HWPX/XLSX/PDF/CP949 into a file
masking extract ./contract.hwpx -o ./contract.md --json

# List supported formats, encodings, and regional detectors
masking formats --json
masking regions --json
```

## Configuration

CLI flags (`--regions`, `--encoding`, `--spans`, `--spans-stdin`, `-o`, `--stdout`, `--overwrite`, `--json`) control per-run behavior; `--regions` overrides `MASKING_REGIONS`.

| Variable | Default | Description |
|---|---|---|
| `MASKING_REGIONS` | `KR` | Default economic-zone modules (`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`, `all`, or `none`) |
| `MAX_INPUT_BYTES` | `10485760` | Maximum input file size in bytes (10 MiB; falls back to `MAX_UPLOAD_BYTES`) |
| `PDF_WORKER_TIMEOUT_SECS` | `15` | Wall-clock timeout in seconds for the isolated PDF extraction subprocess |

## Verification summary

- **Automated tests**: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (**82 tests**: 65 unit + 17 CLI/PDF-worker integration), `docker build` + `docker run --network none`, `scripts/policy.py`, `scripts/comment_ratchet.py`, and `scripts/tests` (**66 tests**) all pass.

See [docs/verification-report.md](docs/verification-report.md) for details and known limitations.

## Documentation

- [Agent Skill (`skills/masking/SKILL.md`)](skills/masking/SKILL.md)
- [Architecture & Security](docs/architecture.md)
- [Economic Zones & Supported Formats](docs/regions-and-formats.md)
- [Verification Report](docs/verification-report.md)
- [Product Intent](intent.md) · [Specification](spec.md) · [Decisions](DECISIONS.md)
- [Repository Rules](AGENTS.md) · [Host Setup](docs/host-setup.md) · [Review Guidance](REVIEW.md) · [Attribution](docs/attribution.md)
