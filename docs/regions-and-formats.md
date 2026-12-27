# Economic Zones & Supported Formats

## 1. Modular economic-zone detectors (`src/detector/`)

`GLOBAL` always runs. One or more regional modules are enabled by default via `MASKING_REGIONS` (default `KR`) and can be overridden per invocation with `--regions <csv>` (`all`, `none`, or comma-separated region codes).

| Code | Economic Zone | Deterministic Rules (Checksum / Format Validated) |
|---|---|---|
| `GLOBAL` | Always active | `EMAIL`, `CARD` (16-digit Luhn, with or without separators) |
| `KR` | Korea | `RRN` (resident/foreigner ID), `CRN` (corporate reg. no.), `BRN` (business reg. no.), KR `PHONE` (mobile/landline) |
| `US` | United States | `SSN` (valid SSA ranges), `EIN` (valid IRS prefixes), NANP `PHONE` |
| `JP` | Japan | `MY_NUMBER` (12-digit check digit), `JP_CORP_NO` (13-digit check digit), JP `PHONE` |
| `CN` | China | `CN_ID` (18-char ISO 7064 MOD 11-2), CN `PHONE` |
| `EU` | European Union | `IBAN` (EU member lengths + ISO 13616 MOD-97), `VAT`, EU international `PHONE` |
| `UK` | United Kingdom (`GB` alias) | `NINO` (HMRC prefix rules), `NHS` (MOD-11), UK `IBAN` (MOD-97), UK `PHONE` |
| `SEA` | Southeast Asia | Singapore `NRIC` (includes FIN under `NRIC`, MOD-11), Malaysia `MYKAD`, SEA international `PHONE` (`+65`, `+60`, `+63`, `+66`, `+62`, `+84`) |
| `GCC` | Gulf / Middle East (`SA` alias) | Saudi `SA_ID` (Luhn), UAE `UAE_ID` (Luhn), GCC `IBAN` (`SA`/`AE`/`QA`/`KW`/`BH`/`OM` MOD-97), GCC `PHONE` |
| `IN` | India | `AADHAAR` (12-digit Verhoeff), `IN_PAN`, India `PHONE` (`+91`) |
| `CA` | Canada | `CA_SIN` (Luhn), NANP `PHONE` |
| `AU` | Australia | `AU_TFN` (ATO MOD-11), `AU_ABN` (ATO MOD-89), AU `PHONE` |
| `LATAM` | Latin America | Brazil `BR_CPF` & `BR_CNPJ` (MOD-11), Mexico `MX_CURP`, LATAM `PHONE` (`+55`, `+52`, `+54`, `+56`, `+57`) |

In addition, callers (such as a local AI agent) can pass contextual entities via `--spans` or `--spans-stdin` using categories such as `PERSON`, `ORG`, `ADDRESS`, `ACCOUNT`, `DRIVER_LICENSE`, `PASSPORT`, `VEHICLE`, `OTHER_PII`, or any structured category above.

## 2. Supported document formats (`src/format/`)

| Category | Input Formats | Output | Key Handling & Exclusions |
|---|---|---|---|
| Plain text | `.txt`, `.md`, `.yaml` (`.log` as `.txt`) | Safe text ext (`.txt`/`.md`/`.yaml`) | UTF-8 (with BOM) + regional legacy encodings; active extensions (`.html`, `.js`, `.svg`) downgraded to `.txt` |
| Structured text | `.json`, `.xml`, `.csv`, `.tsv` | Same extension | Document-wide batched masking; masked JSON numbers become quoted strings; XML rejects `DOCTYPE`/DTD; CSV re-emits valid quoting & embedded newlines |
| Word processors | `.docx`, `.hwpx`, `.odt` | `.md` | Concatenates split XML runs; extracts paragraphs, tables (plus headings in `.docx`/`.odt`); excludes comments and metadata; skips `.docx`/`.odt` deletions and rejects `.hwpx` tracked-deletion markers |
| Spreadsheets | `.xlsx`, `.ods` | `.md` | Neutral `# Sheet N` headings; visible sheets/rows/cols only; resolves only referenced shared strings; excludes raw formulas, comments, metadata |
| Presentations | `.pptx`, `.odp` | `.md` | Neutral `# Slide N` headings; visible slides only; excludes speaker notes, comments, scripts, metadata |
| China public / e-fapiao | `.ofd` (GB/T 33190) | `.md` | Ordered `# Page N` `<TextCode>` extraction; excludes `DocInfo`, signatures, attachments |
| Email | `.eml` | `.md` | Allowlisted `Subject`/`From`/`To`/`Cc`/`Date` + `text/plain` body; excludes routing headers, image markup, attachments; rejects encrypted & HTML-only mail |
| Digital PDF & Hybrid PDF/A-3 | `.pdf` | `.md` | Isolated child worker; `# Page N` text + recognized embedded invoice XML (`CrossIndustryInvoice`, `Invoice`, `CreditNote`, `DebitNote`) in one masking session; rejects encrypted, scanned/mixed, and unrecognized attachments |

## 3. Supported text encodings

`auto`, `utf-8`, `cp949` (`euc-kr`), `shift_jis` (`cp932`), `gb18030` (`gbk`), `windows-1252`, `windows-1256`. Automatic detection checks explicit encoding -> BOM -> strict UTF-8 -> uniquely applicable CJK regional candidate (`KR` -> `CP949`, `JP` -> `Shift_JIS`, `CN` -> `GB18030`). Single-byte legacy encodings (`Windows-1252`, `Windows-1256`) require explicit selection to avoid misdecoding binary input.
