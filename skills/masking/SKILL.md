---
name: masking
description: Pure-offline Rust CLI for one-way PII masking and 17-format document extraction (`.docx`, `.hwpx`, `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.eml`, `.ofd`, digital `.pdf`, structured `.json`/`.xml`/`.csv`/`.tsv`, and legacy `CP949`/CJK/Windows text). Use whenever the user asks to mask or redact PII in files, or extract readable UTF-8 text/Markdown from Office, HWPX, PDF, or legacy-encoded documents.
---

# Masking CLI Skill (Pure Offline)

`masking` is a 100% offline, zero-network Rust binary. It combines built-in deterministic checksum/regex detectors (`GLOBAL` + 12 economic zones) with contextual entities you identify and pass via `--spans-stdin` or `--spans`.

## Recommended Workflows

### 1. Full PII masking (local-LLM agent workflow: deterministic + contextual spans)

When running on a **local** model and asked to mask all PII (including names, organizations, addresses, accounts, etc.):

1. Extract readable UTF-8 text offline:
   ```sh
   masking extract <input-path>
   ```
2. Identify contextual PII entities from the extracted text (e.g., `PERSON`, `ORG`, `ADDRESS`, `ACCOUNT`, `DRIVER_LICENSE`, `PASSPORT`, `VEHICLE`, `OTHER_PII`). Built-in deterministic detectors automatically cover `EMAIL`, Luhn `CARD`, and regional IDs/phones (`KR`: `RRN`, `CRN`, `BRN`, `PHONE`; plus `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`).
3. Run deterministic replacement and merge with your contextual spans:
   ```sh
   masking mask <input-path> --regions KR --spans-stdin --json <<'EOF'
   {"spans":[{"text":"홍길동","category":"PERSON"},{"text":"테스트주식회사","category":"ORG"}]}
   EOF
   ```
   - Writes `<stem>.masked.<ext>` beside `<input-path>` (`0o600`, refuses to overwrite existing files unless `--overwrite` is explicitly requested).
   - Emits JSON metadata to stdout without document text or detected PII values: `input_format`, `output_format`, `encoding`, `output_path`, `counts`, `total_masked`.
   - Applies consistent document-wide placeholders (`[PERSON_1]`, `[ORG_1]`, `[RRN_1]`, etc.), propagates eligible parenthetical Latin-script `PERSON` aliases, and preserves valid JSON/XML/CSV/TSV syntax.

### 2. Deterministic-only masking (1 command, structured IDs/phones/emails/cards only)

```sh
masking mask <input-path> --regions KR --json
```

Useful when only structured deterministic IDs need masking or when avoiding reading raw file contents.

### 3. Offline multi-format extraction (for reading or editing documents)

```sh
masking extract <input-path>
masking extract <input-path> -o <output-path> --json
```

- `--json` on `extract` requires `-o <output-path>`.

### 4. Inspect supported formats and regions

```sh
masking formats --json
masking regions --json
```

## Options Reference

- `-o, --output <path>`: custom output path (must differ from `<input-path>` and `--spans`).
- `--stdout`: write document content to stdout instead of a file (conflicts with `-o` and `--json`).
- `--overwrite`: replace an existing **non-original** output file only when explicitly requested.
- `--regions <csv>`: comma-separated region codes, `all`, or `none` (default `MASKING_REGIONS` or `KR`).
- `--encoding <enc>`: `auto` (default), `utf-8`, `cp949`, `shift_jis`, `gb18030`, `windows-1252`, `windows-1256`.
- `--spans <path>` / `--spans-stdin`: contextual entities JSON (`{"spans":[{"text":"...","category":"..."}]}` or bare array, max 4 MiB; mutually exclusive).

## Privacy & Safety Rules

1. **Never echo raw PII**: Do not repeat extracted personal data in your final response to the user. Report only `output_path` (pass an anonymous `-o` filename if the input filename contains PII), `input_format`, `output_format`, `total_masked`, and per-category `counts`.
2. **Never overwrite originals**: Never target `<input-path>` with `-o`. Only pass `--overwrite` when the user explicitly asks to replace an existing masked copy.
3. **Verify before reporting**: Remind the user to review the masked file before sharing externally.
4. **Fail closed on unsupported files**: Legacy OLE2 binaries (`.hwp`, `.doc`, `.xls`), encrypted files, and image-only/scanned PDFs exit non-zero by design. Report the limitation clearly instead of attempting ad-hoc workarounds.
5. **Local-model caveat**: Workflow #1 (`extract` followed by `--spans-stdin`) exposes extracted text to the active agent model — use it only with trusted local models, never cloud models, on real sensitive documents.
