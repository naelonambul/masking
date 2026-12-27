# Specification

Record agreed observable requirements directly. Connect acceptance criteria to user-visible outcomes and meaningful verification; distinguish unverified assumptions and open questions.

## Summary

`masking`은 로컬 LLM과 12개 경제권 정형 탐지기를 결합해 문서의 개인정보·민감정보를 일관된 플레이스홀더로 마스킹하거나 오프라인으로 텍스트를 추출하는 순수 Rust CLI 및 Agent Skill(`skills/masking/SKILL.md`)이다.

## Requirements

### Functional

1. **멀티 포맷 마스킹 및 오프라인 추출 CLI**
   - `masking mask <input> [options]`: 텍스트·구조화 문서(`.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.yaml`, `.xml`, `.log`), 오피스·공공·이메일 컨테이너(`.docx`, `.hwpx`, `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`, `.eml`), 디지털 `.pdf` 및 하이브리드 `PDF/A-3`(Factur-X/ZUGFeRD·ZATCA 내장 XML) 문서를 마스킹해 기본 `<stem>.masked.<ext>`로 저장한다.
   - `masking extract <input> [options]`: LLM 호출 없이 동일한 17개 포맷·6종 인코딩(`UTF-8`, `CP949/EUC-KR`, `Shift_JIS`, `GB18030`, `Windows-1252`, `Windows-1256`)·격리 PDF 워커 파이프라인으로 UTF-8 텍스트/Markdown을 추출한다.
   - `masking formats [--json]` 및 `masking regions [--json]`: 지원 포맷·인코딩·경제권 목록을 반환한다.
   - 컨테이너·이메일·PDF 문서는 숨은 메타데이터·주석·삭제된 수정 이력·숨겨진 시트/슬라이드·발표자 노트·수식·미인식 첨부파일을 제외하고 가시 콘텐츠만 정규화된 UTF-8 Markdown(`.md`)으로 출력한다. 기본값(`OCR_ENABLED=false`)에서 스캔 PDF·암호화 문서를 fail-closed 거부하며, `OCR_ENABLED=true`로 로컬 `ocr-bridge/`를 활성화한 경우 `.png`/`.jpg`/`.webp` 및 첨부파일 없는 20페이지 이하 스캔 PDF를 OCR 후 처리한다.
   - 구조화 텍스트(`.json`, `.xml`, `.csv`/`.tsv`)는 마스킹 후에도 유효한 구문을 보존한다.
2. **로컬 LLM + 12개 경제권 정형 탐지기 하이브리드 마스킹**
   - OpenAI 호환 로컬 API(`chat` 또는 `responses`)로 문맥 기반 민감정보 스팬을 JSON 추출하고, 공통 `GLOBAL`(`EMAIL`, Luhn `CARD`) + 선택 경제권 모듈(`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`)의 결정적 정규식/체크섬 탐지기와 병합한다.
   - 동일 문서 전체(청크·표·시트·슬라이드·내장 인보이스 XML·탐지된 `PERSON` 뒤 괄호 병기 영문 별칭)에서 동일 개체에 동일한 플레이스홀더(`[PERSON_1]`, `[ORG_1]` 등)를 부여한다.
3. **비덮어쓰기 출력 및 메타데이터 요약**
   - 출력 파일은 기본으로 `create_new(true)` + Unix `0o600` 권한으로 생성해 기존 파일을 덮어쓰지 않으며, `--overwrite` 지정 시에도 원본과 동일한 경로는 거부하고 임시 파일 스테이징 후 원자적 `rename`으로 교체한다.
   - `--json`은 문서 본문과 탐지된 PII 값 없이 메타데이터(`input_format`, `output_format`, `encoding`, `output_path`, `counts`, `total_masked`, `chunks`)만 stdout에 출력한다(`output_path`는 선택된 경로를 그대로 반영). `extract --json`은 `-o <path>`를 필수로 요구한다.
4. **표준 Agent Skill 제공**
   - `skills/masking/SKILL.md`로 Pi·Codex 등 에이전트가 progressive disclosure 방식으로 CLI를 호출하고, 원본 보호·PII 비노출·순차 실행 규칙을 따를 수 있게 한다.
5. **단방향 처리(복원 미지원)**
   - 원본↔플레이스홀더 매핑은 실행 중 메모리에만 유지하고 종료 시 폐기한다.

### Non-functional

- **경량 단일 바이너리**: 웹 프레임워크(`axum`) 없이 순수 Rust CLI 바이너리로 빌드한다.
- **Fail-closed**: LLM 오류, 잘못된 JSON, 미완료 응답, 암호화/손상 문서, 예산 초과 시 부분 출력 파일을 남기지 않고 비정상 종료 코드(`1`: 런타임/포맷/LLM 오류, `2`: 인자 오류)로 종료한다.
- **격리 PDF 워커**: PDF 추출은 `masking --extract-worker pdf` 서브프로세스에서 `env_clear()` 및 하드 타임아웃(`PDF_WORKER_TIMEOUT_SECS`)으로 실행한다.

## Interfaces, data, and dependencies

- **환경변수**: `LLM_BASE_URL`, `ALLOW_REMOTE_LLM`, `ALLOW_CONTAINER_NET`, `LLM_MODEL`, `LLM_API_MODE`, `LLM_API_KEY`, `LLM_API_KEY_FILE`, `LLM_TIMEOUT_SECS`, `CHUNK_MAX_CHARS`, `MAX_INPUT_BYTES` (`MAX_UPLOAD_BYTES` 폴백), `MASKING_REGIONS`, `PDF_WORKER_TIMEOUT_SECS`, `OCR_ENABLED`, `OCR_BASE_URL`, `OCR_TIMEOUT_SECS`.
- **종료 코드**: `0` 성공 · `1` 런타임/포맷/LLM/I/O 오류 · `2` CLI 사용법 오류.
- **주요 Rust 크레이트**: `tokio`, `reqwest`, `serde`, `serde_json`, `regex`, `aho-corasick`, `encoding_rs`, `csv`, `zip`, `quick-xml`, `mail-parser`, `lopdf`, `flate2`, `thiserror`.

## Acceptance criteria

- [x] `masking mask`가 mock OpenAI 서버 및 실제 로컬 LLM과 연동해 17개 포맷·6종 인코딩 문서를 마스킹하고 원본을 덮어쓰지 않는다.
- [x] `masking extract`가 오프라인으로 DOCX/HWPX/CP949/PDF 텍스트를 추출한다.
- [x] `masking --extract-worker pdf`가 실제 서브프로세스로 동작하며 암호화·스캔 PDF를 fail-closed 거부한다.
- [x] `--json` 출력 및 오류 메시지에 문서 본문·탐지 PII 값과 API 키가 포함되지 않는다.
- [x] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `scripts/policy.py`, `scripts/comment_ratchet.py`, `scripts/tests`가 모두 통과한다.
