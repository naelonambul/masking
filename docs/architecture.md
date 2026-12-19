# Architecture & Security

## Pipeline overview

`masking` separates **format extraction** (`src/format/`), **regional deterministic PII detection** (`src/detector/`), and **local LLM span extraction** (`src/llm.rs`, `src/masking.rs`) into orthogonal layers:

```text
Upload (POST /api/mask)
  -> Optional token auth & upload size cap (MAX_UPLOAD_BYTES)
  -> Cheap signature / extension classification
  -> Ephemeral job admission & worker permit (src/jobs.rs)
  -> Bounded extraction (plain/structured, ZIP+XML, EML, or isolated PDF worker)
  -> Single document-wide masking session (GLOBAL + selected regions + LLM spans)
  -> Format-safe rendering (syntax-preserved text or normalized UTF-8 Markdown)
  -> Atomic publish -> Preview / Anonymous Download -> TTL expiry
```

## Core design invariants

1. **Span extraction + deterministic replacement**: The LLM returns strict JSON spans (`{"spans":[{"text":"...","category":"..."}]}`) instead of rewriting the document. Rust merges deterministic and LLM spans (preferring longer spans and deterministic matches on ties) and replaces exact byte ranges using one document-wide `EntityRegistry` with 64-character chunk-boundary overlap.
2. **Normalized output for containers**: Office, public-sector, email, and PDF containers are never reconstructed into native binary files. Only allowlisted visible text, headings (where supported), and tables are rendered into a fresh UTF-8 `.md` artifact, reducing hidden PII exposure from excluded container surfaces (author properties, revision history, comments, speaker notes, hidden sheets/rows/columns, raw formulas, or unreferenced shared strings).
3. **Fail-closed error handling**:
   - After up to 2 retries on transient connection/5xx errors, persistent LLM errors, non-2xx responses, invalid JSON, or incomplete completions (`finish_reason != "stop"` in `chat` mode; `status != "completed"` or non-null `error`/`incomplete_details` in `responses` mode) fail the job with no downloadable output.
   - Encrypted documents (including empty-password PDFs), image-only or textless-image PDF pages (`OcrRequired`), legacy OLE2 binaries (`.hwp`, `.doc`, `.xls`), HTML-only emails, ZIP64/corrupt/generic ZIP archives, and unrecognized PDF attachments are rejected.
4. **Shared resource budgets (`src/format/limits.rs`)**:
   - ZIP entries: `2,048` · Total decompressed bytes: `64 MiB` · Single entry: `16 MiB` · Secondary compression ratio guard: `100x` (for compressed entries > 4 KiB)
   - Extracted UTF-8: `8 MiB` · XML depth: `128` · XML attributes/element: `128`
   - Spreadsheet cells: `250,000` (1,024 cols/row) · MIME parts: `128` · PDF pages: `200`
5. **Isolated PDF worker (`masking --extract-worker pdf`)**:
   - PDF extraction (`lopdf 0.42.0`, default features disabled, patching `RUSTSEC-2026-0187`) runs in a child process with `env_clear()`, bounded stdin/stdout pipes, zero temporary files, and a `15s` hard wall-clock kill timeout.
6. **Memory-only ephemeral retention & log safety**:
   - Raw input buffers are dropped immediately after masking (including on worker panic via `WorkerGuard`).
   - Completed masked outputs are bounded by `max(4 * MAX_UPLOAD_BYTES, 16 MiB)` (oldest-first eviction) and purged after `JOB_TTL_SECS`.
   - Application logs emit only the startup listening address, `job_id`, and boolean success status; raw document content and detected PII are never logged.
7. **HTTP API**:
   - `GET /` — Embedded Web UI (`EN` / `한국어`)
   - `GET /health` — Server status, configured model/base URL, `auth_enabled`, `llm_reachable`, `supported_regions`, `default_regions`, `supported_formats`, `supported_encodings`
   - `POST /api/mask` — Multipart upload (`file`, optional `regions`, optional `encoding`) -> `202 Accepted`
   - `GET /api/jobs/{id}` — Job status, `stage`, chunk progress, `input_format`, `output_format`, `regions`, `category_counts`
   - `GET /api/jobs/{id}/preview` — Masked UTF-8 text (`no-store`, `nosniff`)
   - `GET /api/jobs/{id}/download` — Anonymous attachment (`masked-<short_id>.<ext>`)
