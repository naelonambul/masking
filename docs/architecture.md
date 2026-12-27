# Architecture & Security

## Pipeline overview

`masking` is a synchronous, zero-network Rust binary separating **CLI parsing & safe output** (`src/cli.rs`), **format extraction** (`src/format/`), **regional deterministic PII detection** (`src/detector/`), **entity-registry replacement** (`src/masking.rs`), and **pipeline orchestration** (`src/pipeline.rs`):

```text
CLI invocation (masking extract / masking mask)
  -> Strict argument & offline config validation (src/config.rs)
  -> Input size cap (MAX_INPUT_BYTES) & signature / extension classification
  -> Bounded extraction (plain/structured, ZIP+XML, EML, or isolated PDF worker)
  |
  +--> [extract]: write UTF-8 text/Markdown to stdout (default) or -o <path> (+ --json metadata)
  |
  +--> [mask]:
         -> Deterministic detection (GLOBAL + selected regions) + optional --spans / --spans-stdin (<= 4 MiB)
         -> Single document-wide EntityRegistry replacement (longest-span & deterministic tiebreak)
         -> Format-safe rendering (syntax-preserved text or normalized UTF-8 Markdown)
         -> Non-clobber file write (0o600, create_new by default; staged temp + rename on --overwrite)
         -> JSON metadata summary on stdout without document contents or detected PII values (--json)
```

## Core design invariants

1. **Zero-network deterministic replacement**: `masking` contains no HTTP client, async runtime, or LLM caller. Built-in checksum/regex detectors (`GLOBAL` + 12 regions) and optional caller-supplied contextual spans (`--spans` / `--spans-stdin`) are matched document-wide with Aho-Corasick, resolved by longest-span priority (preferring deterministic matches on ties), and replaced using one `EntityRegistry` with eligible parenthetical Latin-script `PERSON` alias propagation.
2. **Normalized output for containers**: Office, public-sector, email, and PDF containers are never reconstructed into native binary files. Only allowlisted visible text, headings (where supported), and tables are rendered into a fresh UTF-8 `.md` artifact, reducing hidden PII exposure from excluded container surfaces (author properties, revision history, comments, speaker notes, hidden sheets/rows/columns, raw formulas, or unreferenced shared strings).
3. **Fail-closed validation**:
   - Encrypted documents (including empty-password PDFs), image-only or textless-image PDF pages (`OcrRequired`), legacy OLE2 binaries (`.hwp`, `.doc`, `.xls`), HTML-only emails, ZIP64/corrupt/generic ZIP archives, unrecognized PDF attachments, malformed `--spans` JSON, and oversized inputs/spans exit non-zero without writing partial output.
4. **Shared resource budgets (`src/format/limits.rs`)**:
   - ZIP entries: `2,048` · Total decompressed bytes: `64 MiB` · Single entry: `16 MiB` · Secondary compression ratio guard: `100x` (for compressed entries > 4 KiB)
   - Extracted UTF-8: `8 MiB` · XML depth: `128` · XML attributes/element: `128`
   - Spreadsheet cells: `250,000` (1,024 cols/row) · MIME parts: `128` · PDF pages: `200` · Contextual spans JSON: `4 MiB`
5. **Isolated PDF worker (`masking --extract-worker pdf`)**:
   - PDF extraction (`lopdf 0.42.0`, default features disabled) runs in a child process with `env_clear()`, bounded stdin/stdout pipes, zero temporary files, and a configurable wall-clock kill timeout (`PDF_WORKER_TIMEOUT_SECS`, default `15s`).
6. **Non-destructive output & metadata-only JSON summary**:
   - Default output refuses to overwrite existing files via `OpenOptions::create_new(true)` (`0o600` on Unix, removing the target if `write_all` fails) and refuses `output == input` or `output == spans` even with `--overwrite`.
   - `--overwrite` stages a sibling temp file before atomic `rename`, avoiding truncation through symlinks.
   - `--json` outputs metadata (`input_format`, `output_format`, `encoding`, `output_path`, `counts`, `total_masked`) without document text or detected PII spans (`output_path` reflects the chosen path); `extract --json` requires `-o <path>` so raw text is never emitted to stdout.
7. **CLI interface (`src/cli.rs`)**:
   - `masking mask <input> [-o <path> | --stdout] [--overwrite] [--json] [--regions <csv>] [--encoding <enc>] [--spans <path> | --spans-stdin]`
   - `masking extract <input> [-o <path> | --stdout] [--overwrite] [--json] [--encoding <enc>]`
   - `masking formats [--json]`
   - `masking regions [--json]`
