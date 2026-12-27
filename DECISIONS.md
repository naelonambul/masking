# Decisions

Record material product or architecture choices with the date, decision, rationale and issue or PR link. Routine PRs need no entry.

## 2026-12-06 — Simplify the template workflow

Retire `changes/` packets, the local digest-bound approval machinery in `repo.py` and `contracts.py`, per-file byte caps, template-only evaluations and hooks. Agree on plans in conversation, edit canonical root documents directly and summarize implementation evidence in PRs. This reduces duplicate records while preserving focused checks for prose, repository hygiene and new Python comments. [Issue #64](https://github.com/naelonambul/sdlc-project-template-agent/issues/64)

## 2026-12-12 — GPT-6.3 Astra workflow migration

Treat an explicit, scoped implementation request as agreement for that scope while preserving owner escalation for product ambiguity, changed decisions, irreversible uncertainty, independent review and merge authorization. This reduces repeated confirmation friction without restoring local approval machinery.

Strengthen index-mode, tracked-link and copy-managed inventory checks under text-policy schema 3, and close the comment-ratchet gap for renames into scope. Preserve the 65536-byte prose ceiling, five canonical skills, existing comment restrictions and fail-closed CI. Rationale: reproducible upgrades and stronger behavioral guardrails without adding adopter workflow artifacts. [PR #69](https://github.com/naelonambul/sdlc-project-template-agent/pull/69)

## 2026-12-20 — Personal Rust masking server using OpenAI-compatible local LLM

Build `masking` as a personal, self-hosted Rust HTTP server that masks Korean-context personal information in text-based documents via an OpenAI-compatible local LLM API and returns downloadable masked files for manual upload to frontier LLMs. One-way masking only (no unmasking or persistent PII mapping store). Rationale: Rust provides memory safety and headroom as document workloads grow heavier; OpenAI-compatible local APIs support Ollama, LM Studio, vLLM, and llama-server without vendor lock-in; omitting unmasking eliminates persistent PII mapping risk. (Owner decision in initial project kickoff; no issue/PR link yet.)

## 2026-12-20 — v1 masking pipeline, encoding, async jobs, and access controls

Adopt four v1 design decisions: (1) hybrid detection combining local LLM JSON span extraction with deterministic Korean structured PII regex/checksum detectors and deterministic placeholder replacement to preserve document logic/formatting; (2) automatic UTF-8 and CP949/EUC-KR decoding for Korean legacy text documents; (3) async job IDs with per-chunk progress tracking and ephemeral TTL-bound masked downloads; (4) `127.0.0.1:8080` default bind with configurable bind address and optional `MASKING_ACCESS_TOKEN` protection on `/api/*`. Rationale: prevents local LLM rewrite corruption and structured-PII misses, handles real-world Korean encodings and slow local inference cleanly, and supports optional LAN/Tailscale access safely. (Owner decision in initial project kickoff; no issue/PR link yet.)

## 2026-12-20 — Modular economic-zone structured PII detectors

Refactor deterministic structured PII detection into an economic-zone modular architecture (`global` always active + selectable regional modules `KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, and `LATAM`, configured via `MASKING_REGIONS` default and optional per-upload override). Rationale: groups real-world cross-border document formats by major global economic zone while keeping each region's official checksum/format rules isolated to avoid cross-region false positives and simplify future expansion. (Owner decision in conversation; no issue/PR link yet.)

## 2026-12-20 — Phase 2A & 2B multi-format extraction and normalized output

Add a pure-Rust `src/format/` adapter layer orthogonal to regional PII detectors: (1) multilingual legacy text encodings (`Shift_JIS`, `GB18030`, `Windows-1252`, `Windows-1256` alongside UTF-8/CP949) and syntax-preserving masking for JSON, XML, and CSV/TSV; (2) bounded in-memory ZIP+XML extraction (`zip` pure-Rust Deflate + `quick-xml` without DOCTYPE/DTD) for `.docx`, Korean public-sector `.hwpx`, and EU/UK `.odt` normalized to Markdown (`.md`). Rationale: rebuilding native Office containers risks leaking PII in hidden metadata, comments, or revision history, whereas allowlisted extraction into normalized `.md` eliminates hidden PII surfaces and maximizes frontier LLM utility. Legacy binaries (`.hwp`, `.doc`, `.xls`), encrypted files, and PDFs remain fail-closed until dedicated isolated phases. (Owner approval of GPT-6.3 Astra architectural proposal; no issue/PR link yet.)

## 2026-12-20 — Phase 2C spreadsheet and presentation containers

Extend the pure-Rust ZIP+XML adapter layer to `.xlsx`, `.ods`, `.pptx`, and `.odp`, normalized to Markdown (`.md`) with neutral sheet/slide headings (`# Sheet 1`, `# Slide 1`). Exclude hidden sheets/rows/columns, raw formulas, unreferenced shared strings, hidden slides, speaker notes, comments, and document properties, and enforce a bounded spreadsheet cell budget (250,000 visited cells). Rationale: preserves cross-sheet and cross-slide entity consistency for frontier LLM analysis while preventing PII leakage from hidden workbook/deck surfaces and sparse-coordinate DoS. (Owner approval of phased roadmap; no issue/PR link yet.)

## 2026-12-20 — Phase 2D EML and China OFD adapters

Add pure-Rust `.eml` (using `mail-parser`, allowlisted `Subject`/`From`/`To`/`Cc`/`Date` headers and `text/plain` body, bounded to 128 MIME parts, rejecting encrypted or HTML-only messages and excluding routing headers/attachments) and `.ofd` (China GB/T 33190 ZIP+XML container over `package.rs`/`xml.rs`, extracting ordered page `<TextCode>` content while excluding signatures, attachments, and `DocInfo` metadata), both normalized to `.md`. Rationale: covers email workflows and China public/e-fapiao documents while preserving strict fail-closed privacy boundaries. (Owner approval of phased roadmap; no issue/PR link yet.)

## 2026-12-20 — Phase 2E & 2F isolated digital PDF and hybrid PDF/A-3 e-invoices

Add digital `.pdf` and hybrid `PDF/A-3` (Factur-X/ZUGFeRD CII XML and ZATCA/Peppol UBL XML) extraction using `lopdf` (>= 0.42) inside an isolated child worker process (`masking --extract-worker pdf`) communicating over bounded stdin/stdout pipes with a hard wall-clock kill timeout and zero temp files. Reject any encrypted PDF (including empty-password encryption), scanned/image-only or mixed scanned pages (`OCR_REQUIRED`), pages exceeding 200, and unrecognized embedded files; normalize visible page text and recognized embedded invoice XML into one `.md` output sharing a single masking session. Rationale: isolates PDF parser resource/stack risks from the async server, prevents hidden PII leakage in hybrid invoice XML attachments, and fails closed on scanned documents. (Owner approval of phased roadmap; no issue/PR link yet.)

## 2026-12-20 — Phase 3 optional local OCR bridge and bilingual alias masking

Add opt-in local OCR (`OCR_ENABLED=false` by default) for `.png`/`.jpg`/`.webp` images and scanned/mixed `.pdf` documents (up to 20 pages, no attachments) via a standalone `ocr-bridge/` companion directory (`ocr-bridge/ocr_bridge.py`, `Dockerfile`, `compose.yml`, `requirements.txt`; wrapping `PaddleOCR 3.8` / `PP-DocLayoutV4` + `pypdfium2` + `llama-server` `PaddleOCR-VL-1.8-GGUF` on `127.0.0.1:8083`) plus root `Dockerfile`/`.dockerignore`/`compose.yml` (`--profile ocr`), alongside deterministic parenthetical bilingual `PERSON` alias propagation (`박지민 (Park Jimin)` → `[PERSON_1] ([PERSON_1])`). Complete PDF preflight still runs inside the isolated Rust worker before any OCR call, OCR requires loopback (or explicit `ALLOW_CONTAINER_NET=true` single-label Docker service DNS / `host.docker.internal`) for both `OCR_BASE_URL` and `LLM_BASE_URL` even when `ALLOW_REMOTE_LLM=true`, `OCR_BRIDGE_ALLOW_CONTAINER_NET=true` is required inside Docker bridge networking, and default `OCR_ENABLED=false` preserves the existing scanned-PDF rejection. Rationale: empirical testing showed standalone VLM drops table columns on mild tilt while PaddleX's 25k+ lines of layout postprocessing are impractical to rewrite in Rust; isolating the bridge in `ocr-bridge/` and containerizing `masking` keeps `scripts/` strictly for template policy tooling and supports both Docker Compose and native setups cleanly. (Owner approval of GPT-6.3 Astra lean design; no issue/PR link yet.)

## 2026-12-27 — Convert `masking` from HTTP web server to standalone CLI and Agent Skill

Remove the HTTP server, embedded Web UI, in-memory job queue, and web-only dependencies (`axum`, `src/server.rs`, `src/jobs.rs`, `static/index.html`, `tests/http.rs`, `compose.yml`), exposing a pure Rust CLI (`mask`, `extract`, `formats`, `regions`, plus internal `--extract-worker pdf`) backed by a reusable `src/pipeline.rs` module and paired with a standard Agent Skill (`skills/masking/SKILL.md`). Rationale: keeping `masking` as a focused single-binary CLI + Skill lets agent harnesses (such as Pi inside Local AI Hub) invoke PII masking and 17-format document extraction cleanly via `bash` and progressive skill disclosure without running a duplicate web server, job queue, or auth layer. (Owner decision in conversation; local changes pending review.)

## 2026-12-27 — Remove LLM/OCR networking so `masking` is a 100% offline deterministic CLI

Remove `src/llm.rs`, `src/ocr.rs`, `ocr-bridge/`, `reqwest`, `tokio`, and all LLM/OCR URL configuration from `masking`, adding `--spans <path>` and `--spans-stdin` (4 MiB cap) so calling local agents (such as Pi) supply contextual entities (`PERSON`, `ORG`, `ADDRESS`, etc.) directly while `masking` performs pure-offline 17-format extraction, 12-region deterministic detection, and consistent document-wide placeholder replacement. Rationale: when invoked by a local LLM agent like Pi, calling a second LLM inside `masking` is redundant and reintroduces network/credential config and single-GPU contention; a zero-network synchronous binary shrinks binary size (`4.81 MiB`), removes all external URL/API-key configuration, and guarantees deterministic replacement offline. (Owner decision in conversation.)
