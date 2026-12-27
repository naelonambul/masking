# Verification Report

Observed verification results updated **2026-12-27** (pure-offline zero-network CLI + Agent Skill conversion).

## 1. Automated checks (2026-12-27)

| Command | Scope | Result |
|---|---|---|
| `cargo fmt --check` | Rust formatting | PASS |
| `cargo clippy --all-targets -- -D warnings` | Static lints (zero warnings) | PASS |
| `cargo test` | 65 unit tests + 17 offline CLI & real PDF-worker subprocess tests | PASS (82/82) |
| `cargo build --release --locked` | Pure-offline synchronous CLI binary (`4.81 MiB`, arm64) | PASS |
| `docker build` + `docker run --network none` | Container build and zero-network masking smoke test | PASS |
| `python3 scripts/policy.py` | Tracked Markdown allowlist, links, prose byte ceiling, forbidden paths | PASS |
| `python3 scripts/comment_ratchet.py --base HEAD` | Comment policy gate | PASS |
| `python3 -m unittest discover -s scripts/tests -p 'test_*.py'` | Repository guardrail test suite | PASS (66/66) |

Automated tests cover:
- All 12 economic-zone detectors + `GLOBAL` (valid/invalid checksums, digit/alphanumeric boundaries, cross-region isolation).
- Regional encodings (`UTF-8`, `CP949`, `Shift_JIS`, `GB18030`, `Windows-1252`, `Windows-1256`), binary rejection, syntax-safe JSON/XML/CSV/TSV masking.
- Synthetic `.docx`, `.hwpx`, `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`, `.eml`, digital `.pdf`, and hybrid PDF/A-3 invoice fixtures, including hidden-surface canary absence and ZIP/cell/page/MIME limits.
- Real synchronous subprocess execution of `masking --extract-worker pdf` via `CARGO_BIN_EXE_masking`.
- Offline CLI `mask`, `extract`, `formats`, `regions`, `--spans` / `--spans-stdin` (canonical object and bare array, parenthetical Latin-script `PERSON` alias propagation, deterministic + contextual merge, 4 MiB cap), `--json` metadata summary (omitting document text and detected PII values), `--stdout` conflict validation, non-clobber default vs `--overwrite`, input/spans overwrite refusal, and fail-closed errors on malformed/encrypted/scanned inputs.

## 2. Unverified paths & known limitations

- Container format tests use synthetic fixtures rather than third-party Word/Hangul/LibreOffice/PDF files.
- PDF worker isolation enforces bounded pipe I/O and wall-clock timeout (`PDF_WORKER_TIMEOUT_SECS`) without OS-level `rlimit`/cgroup caps inside the CLI itself (rely on container sandboxing when running untrusted inputs).
- Hybrid PDF/A-3 recognition validates allowed e-invoice XML roots (`CrossIndustryInvoice`, `Invoice`, `CreditNote`, `DebitNote`) rather than full XSD schema validation.
- Legacy binary formats (`.hwp`, `.doc`, `.xls`), scanned/image-only PDFs, ZIP64 archives, nested tables, HTML-only emails, and encrypted files are intentionally rejected.
- Deterministic masking alone covers structured IDs/phones/emails/cards; contextual entities (names, organizations, addresses) require caller-supplied `--spans` / `--spans-stdin` (e.g., from a trusted local agent). Always review masked output before sharing externally.
