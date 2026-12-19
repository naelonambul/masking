# Verification Report

Observed verification results as of **2026-12-20**.

## 1. Automated checks

| Command | Scope | Result |
|---|---|---|
| `cargo fmt --check` | Rust formatting | PASS |
| `cargo clippy --all-targets -- -D warnings` | Static lints (zero warnings) | PASS |
| `cargo test` | 73 unit tests + 24 HTTP & real PDF-worker subprocess integration tests | PASS (97/97) |
| `python3 scripts/policy.py` | Tracked Markdown allowlist, links, prose byte ceiling, forbidden paths | PASS |
| `python3 scripts/comment_ratchet.py --base HEAD` | Comment policy gate | PASS |
| `python3 -m unittest discover -s scripts/tests -p 'test_*.py'` | Repository guardrail test suite | PASS (66/66) |

Automated tests cover:
- All 12 economic-zone detectors + `GLOBAL` (valid checksums, invalid checksums, digit/alphanumeric boundaries, cross-region isolation).
- Regional encodings (`UTF-8`, `CP949`, `Shift_JIS`, `GB18030`, `Windows-1252`, `Windows-1256`), binary rejection, syntax-safe JSON/XML/CSV masking.
- Synthetic in-memory `.docx`, `.hwpx`, `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`, `.eml`, digital `.pdf`, and synthetic PDF 1.7 + embedded invoice XML (`CrossIndustryInvoice` / `Invoice`) fixtures, including hidden-metadata/comment/formula/speaker-note canary absence and ZIP/cell/page/MIME limit enforcement.
- Real subprocess execution of `masking --extract-worker pdf` via `CARGO_BIN_EXE_masking`.
- Fail-closed behavior on LLM 5xx, malformed JSON, non-`stop` chat completions, incomplete Responses API payloads, scanned PDFs, encrypted PDFs, and worker panics.
- Access-token auth enforcement and tracing log-safety (zero raw PII in captured logs).

## 2. Live 12-economic-zone verification (`llama.cpp`)

- **Runtime**: `llama.cpp` CUDA build `b13489` on a local RTX 3090 24 GiB workstation, forwarded to loopback via SSH tunnel (`LLM_API_MODE=chat`).
- **Model**: `Muse-Glimmer-1.5-30B-UD-Q4_K_XL.gguf` + `dflash-Muse-Glimmer-1.5-30B-Q4_K_M.gguf` (`--spec-type draft-dflash2 --reasoning-effort low -ngl 99 -c 16384`; VRAM `18,080 MiB` used).
- **Documents**: Synthetic native-language / realistic business documents containing regional checksum-valid IDs, names, organizations, addresses, emails, and phones.

| Region | Result | Latency | Detected & Masked Counts | PII Leaks |
|---|---|---:|---|---:|
| `KR` | PASS | `2.76s` | `ORG:2`, `PERSON:4`, `BRN:1`, `RRN:1`, `PHONE:1`, `EMAIL:1`, `ADDRESS:1` | 0 |
| `KR,US,EU,GCC` (JSON) | PASS | `2.17s` | `PERSON:1`, `SSN:1`, `IBAN:1`, `SA_ID:1`, `PHONE:1` (`JSON REPARSE: OK`) | 0 |
| `US` | PASS | `2.07s` | `SSN:1`, `EIN:1`, `PHONE:1`, `EMAIL:1`, `PERSON:2`, `ORG:2`, `ADDRESS:1` | 0 |
| `JP` | PASS | `2.84s` | `MY_NUMBER:1`, `JP_CORP_NO:1`, `PHONE:1`, `EMAIL:1`, `PERSON:2`, `ORG:2`, `ADDRESS:1` | 0 |
| `CN` | PASS | `2.85s` | `CN_ID:1`, `PHONE:1`, `EMAIL:1`, `PERSON:2`, `ADDRESS:1` | 0 |
| `EU` | PASS | `2.07s` | `IBAN:1`, `VAT:1`, `PHONE:1`, `EMAIL:1`, `PERSON:2`, `ORG:2`, `ADDRESS:1` | 0 |
| `UK` | PASS | `2.84s` | `NINO:1`, `NHS:1`, `IBAN:1`, `PHONE:1`, `EMAIL:1`, `PERSON:2`, `ADDRESS:1` | 0 |
| `SEA` | PASS | `4.12s` | `NRIC:1`, `MYKAD:3`\*, `PHONE:2`, `EMAIL:1`, `PERSON:2` | 0 |
| `GCC` | PASS | `2.84s` | `SA_ID:1`, `UAE_ID:1`, `IBAN:1`, `PHONE:1`, `EMAIL:1`, `PERSON:3` | 0 |
| `IN` | PASS | `1.81s` | `AADHAAR:1`, `IN_PAN:1`, `PHONE:1`, `EMAIL:1`, `PERSON:2`, `ADDRESS:1` | 0 |
| `CA` | PASS | `4.13s` | `CA_SIN:1`, `PHONE:1`, `EMAIL:1`, `PERSON:2`, `ADDRESS:1` | 0 |
| `AU` | PASS | `2.07s` | `AU_TFN:1`, `AU_ABN:1`, `PHONE:1`, `EMAIL:1`, `PERSON:2`, `ORG:1`, `ADDRESS:1` | 0 |
| `LATAM` | PASS | `2.34s` | `BR_CPF:1`, `BR_CNPJ:1`, `MX_CURP:1`, `PHONE:2`, `EMAIL:1`, `PERSON:4` | 0 |

*\* Observation: In the `SEA` sample, the local LLM tagged a Malaysian person name as `MYKAD` instead of `PERSON`; the name was still consistently masked with zero leaks.*

## 3. Live OpenAI Responses API verification

- **Configuration**: `ALLOW_REMOTE_LLM=true`, `LLM_API_MODE=responses`, `LLM_BASE_URL=https://api.openai.com/v1`, `LLM_MODEL=gpt-6-luna`.
- **Result**: Synthetic Korean document masked in `~2s` (`PERSON:2`, `PHONE:1`, `EMAIL:1`, `ADDRESS:1`, 0 PII leaks, consistent `[PERSON_1]`).

## 4. Unverified paths & known limitations

- Container format tests used synthetic fixtures rather than third-party real-world Word/Hangul/LibreOffice/PDF files.
- PDF worker isolation enforces bounded pipe I/O and a 15-second wall-clock kill timeout, without OS-level `rlimit`/cgroup memory caps.
- Hybrid PDF/A-3 recognition validates allowed e-invoice XML roots (`CrossIndustryInvoice`, `Invoice`, `CreditNote`, `DebitNote`) rather than full XSD schema validation.
- Legacy binary formats (`.hwp`, `.doc`, `.xls`), OCR for scanned PDFs, ZIP64 archives, nested tables, HTML-only emails, and encrypted files are intentionally deferred/rejected.
- Automated masking does not guarantee zero false negatives on arbitrary documents; always review the local preview before uploading to a frontier model.
