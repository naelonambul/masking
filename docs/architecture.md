# Architecture & Security

## Pipeline overview

`masking` separates **CLI argument parsing & safe file output** (`src/cli.rs`), **format extraction** (`src/format/`), **regional deterministic PII detection** (`src/detector/`), **local LLM span extraction** (`src/llm.rs`, `src/masking.rs`), and **reusable orchestration** (`src/pipeline.rs`) into orthogonal layers:

```text
CLI invocation (masking mask / masking extract)
  -> Strict argument & environment validation (src/config.rs, no API keys in argv)
  -> Input size cap (MAX_INPUT_BYTES) & cheap signature / extension classification
  -> Bounded extraction (plain/structured, ZIP+XML, EML, isolated PDF worker, or opt-in OCR)
  -> Single document-wide masking session (GLOBAL + selected regions + LLM spans)
  -> Format-safe rendering (syntax-preserved text or normalized UTF-8 Markdown)
  -> Non-clobber file write (0600, create_new by default; staged temp + rename on --overwrite)
  -> JSON metadata summary on stdout without document contents or detected PII spans (--json)
```

## Core design invariants

1. **Span extraction + deterministic replacement**: The LLM returns strict JSON spans (`{"spans":[{"text":"...","category":"..."}]}`) instead of rewriting the document. Rust merges deterministic and LLM spans (preferring longer spans and deterministic matches on ties) and replaces exact byte ranges using one document-wide `EntityRegistry` with 64-character chunk-boundary overlap and eligible parenthetical Latin-script `PERSON` alias propagation.
2. **Normalized output for containers**: Office, public-sector, email, and PDF containers are never reconstructed into native binary files. Only allowlisted visible text, headings (where supported), and tables are rendered into a fresh UTF-8 `.md` artifact, reducing hidden PII exposure from excluded container surfaces (author properties, revision history, comments, speaker notes, hidden sheets/rows/columns, raw formulas, or unreferenced shared strings).
3. **Fail-closed error handling**:
   - After up to 2 retries on transient connection/5xx errors, persistent LLM errors, non-2xx responses, invalid JSON, or incomplete completions (`finish_reason != "stop"` in `chat` mode; `status != "completed"` or non-null `error`/`incomplete_details` in `responses` mode) exit non-zero without writing a partial output file.
   - Encrypted documents (including empty-password PDFs), image-only or textless-image PDF pages (`OcrRequired` when `OCR_ENABLED=false`), legacy OLE2 binaries (`.hwp`, `.doc`, `.xls`), HTML-only emails, ZIP64/corrupt/generic ZIP archives, and unrecognized PDF attachments are rejected.
4. **Shared resource budgets (`src/format/limits.rs`)**:
   - ZIP entries: `2,048` · Total decompressed bytes: `64 MiB` · Single entry: `16 MiB` · Secondary compression ratio guard: `100x` (for compressed entries > 4 KiB)
   - Extracted UTF-8: `8 MiB` · XML depth: `128` · XML attributes/element: `128`
   - Spreadsheet cells: `250,000` (1,024 cols/row) · MIME parts: `128` · PDF pages: `200` (OCR cap: `20` pages)
5. **Isolated PDF worker (`masking --extract-worker pdf`)**:
   - PDF extraction (`lopdf 0.42.0`, default features disabled) runs in a child process with `env_clear()`, bounded stdin/stdout pipes, zero temporary files, and a configurable wall-clock kill timeout (`PDF_WORKER_TIMEOUT_SECS`, default `15s`).
6. **Non-destructive output & metadata-only JSON summary**:
   - Default output refuses to overwrite existing files via `OpenOptions::create_new(true)` (`0o600` on Unix, removing the target if `write_all` fails) and refuses `input == output` even with `--overwrite`.
   - `--overwrite` stages a sibling temp file before atomic `rename`, avoiding truncation through symlinks.
   - `--json` outputs metadata (`input_format`, `output_format`, `encoding`, `output_path`, `counts`, `total_masked`, `chunks`) without document text or detected PII spans (`output_path` reflects the chosen filename); `extract --json` requires `-o <path>` so raw text is never emitted to stdout.
7. **CLI interface (`src/cli.rs`)**:
   - `masking mask <input> [-o <path> | --stdout] [--overwrite] [--json] [--regions <csv>] [--encoding <enc>] [--model <id>] [--base-url <url>] [--api-mode <chat|responses>] [--allow-remote-llm] [--allow-container-net] [--ocr] [--ocr-base-url <url>]`
   - `masking extract <input> [-o <path> | --stdout] [--overwrite] [--json] [--encoding <enc>] [--ocr] [--ocr-base-url <url>]`
   - `masking formats [--json]`
   - `masking regions [--json]`
