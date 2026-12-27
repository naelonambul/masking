---
name: masking
description: Mask personal and confidential information (PII) in local documents or extract UTF-8 text/Markdown from Office, HWPX, PDF, email, and legacy-encoded files using the local `masking` CLI. Use whenever the user asks to redact, anonymize, or mask PII in files, prepare sensitive documents for external sharing, or extract readable text from `.docx`, `.hwpx`, `.xlsx`, `.pptx`, `.odt`, `.ods`, `.odp`, `.eml`, `.ofd`, `.pdf`, or `CP949` documents.
---

# Masking CLI Skill

Use the `masking` CLI binary to perform one-way PII masking (hybrid deterministic detectors + configured OpenAI-compatible LLM, loopback-only by default unless `ALLOW_REMOTE_LLM` / `ALLOW_CONTAINER_NET` is enabled) or offline multi-format document extraction.

## Core Commands

### 1. Mask PII in a document (recommended default)

```sh
masking mask <input-path> --json
```

- Writes `<stem>.masked.<ext>` beside `<input-path>` without overwriting existing files.
- Prints a JSON metadata summary to stdout without document contents or detected PII values: `input_format`, `output_format`, `encoding`, `output_path`, `counts`, `total_masked`, `chunks`. (Note: `output_path` echoes the target path; pass an anonymous `-o` filename if the original filename itself contains PII.)
- Supported options:
  - `-o, --output <path>`: custom output path (must differ from `<input-path>`).
  - `--regions <csv>`: comma-separated economic zones (`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`, `all`, or `none`). Default comes from `MASKING_REGIONS` (usually `KR`). `GLOBAL` (`EMAIL`, Luhn `CARD`) always runs.
  - `--encoding <enc>`: `auto` (default), `utf-8`, `cp949`, `shift_jis`, `gb18030`, `windows-1252`, `windows-1256`.
  - `--overwrite`: replace an existing **non-original** output file only when explicitly requested by the user.
  - `--ocr`: enable local OCR only when an OCR service is configured (`OCR_BASE_URL`).

### 2. Extract document text offline (no LLM call)

```sh
masking extract <input-path> -o <output-path> --json
```

Or stream extracted UTF-8 Markdown/text directly to stdout when inspecting a non-sensitive file:

```sh
masking extract <input-path>
```

- Pure Rust offline extraction for `.docx`, `.hwpx`, `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.eml`, `.ofd`, digital `.pdf` (isolated worker), and legacy-encoded text (`CP949`, `Shift_JIS`, `GB18030`, `Windows-1252`, `Windows-1256`).
- `--json` requires `-o <output-path>` so raw text is not mixed into JSON output.

### 3. Discover supported formats and regions

```sh
masking formats --json
masking regions --json
```

## Required Privacy & Safety Rules

1. **Mask before reading when PII masking is requested**: Run `masking mask <input> --json` first and work from the masked output file. Do **not** read or echo raw PII from the original file into your response.
2. **Never overwrite originals**: Never target the original file with `-o`. Do not pass `--overwrite` unless the user explicitly asks to replace an existing masked copy.
3. **Never pass secrets on the command line**: `LLM_BASE_URL`, `LLM_MODEL`, and `LLM_API_KEY` / `LLM_API_KEY_FILE` are supplied by the runtime environment (do not enable `--allow-remote-llm` for real sensitive documents). Never print or inspect secret env vars or key files.
4. **Report counts, not raw PII**: Summarize `output_path` (using an anonymous `-o` name if the input filename contains PII), `input_format`, `output_format`, `total_masked`, and per-category `counts` from the JSON output. Remind the user to review the masked copy before sharing externally.
5. **Fail closed on unsupported files**: Legacy OLE2 binaries (`.hwp`, `.doc`, `.xls`), encrypted files, and scanned PDFs (without OCR) exit non-zero by design. Report the exact limitation clearly instead of attempting ad-hoc workarounds that could leak hidden metadata.
6. **Batch requests**: When asked to mask multiple files, run `masking mask <file> --json` sequentially (local GPU inference is single-slot) and aggregate per-file summaries.
