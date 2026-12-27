# Specification

Record agreed observable requirements directly. Connect acceptance criteria to user-visible outcomes and meaningful verification; distinguish unverified assumptions and open questions.

## Summary

`masking`은 네트워크 의존성이 없는 순수 오프라인 Rust CLI 및 Agent Skill(`skills/masking/SKILL.md`)로, 17개 문서 포맷의 오프라인 텍스트 추출과 12개 경제권 정형 탐지기 + 호출자 제공 문맥 개체(`--spans` / `--spans-stdin`) 병합 마스킹을 제공한다.

## Requirements

### Functional

1. **멀티 포맷 마스킹 및 오프라인 추출 CLI**
   - `masking mask <input> [options]`: 텍스트·구조화 문서(`.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.yaml`, `.xml`, `.log`), 오피스·공공·이메일 컨테이너(`.docx`, `.hwpx`, `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`, `.eml`), 디지털 `.pdf` 및 하이브리드 `PDF/A-3`(Factur-X/ZUGFeRD·ZATCA 내장 XML) 문서를 마스킹해 기본 `<stem>.masked.<ext>`로 저장한다.
   - `masking extract <input> [options]`: 동일한 17개 포맷·6종 인코딩(`UTF-8`, `CP949/EUC-KR`, `Shift_JIS`, `GB18030`, `Windows-1252`, `Windows-1256`)·격리 PDF 워커 파이프라인으로 UTF-8 텍스트/Markdown을 추출한다.
   - `masking formats [--json]` 및 `masking regions [--json]`: 지원 포맷·인코딩·경제권 목록을 반환한다.
   - 컨테이너·이메일·PDF 문서는 숨은 메타데이터·주석·삭제된 수정 이력·숨겨진 시트/슬라이드·발표자 노트·수식·미인식 첨부파일을 제외하고 가시 콘텐츠만 정규화된 UTF-8 Markdown(`.md`)으로 출력한다. 스캔/이미지 PDF, 암호화 문서, 레거시 OLE2 바이너리는 fail-closed 거부한다.
   - 구조화 텍스트(`.json`, `.xml`, `.csv`/`.tsv`)는 마스킹 후에도 유효한 구문을 보존한다.
2. **12개 경제권 정형 탐지기 + 선택적 문맥 스팬 병합**
   - 공통 `GLOBAL`(`EMAIL`, Luhn `CARD`)과 선택 경제권 모듈(`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`)의 결정적 정규식/체크섬 탐지기를 실행한다.
   - `--spans <path>` 또는 `--spans-stdin`(최대 4 MiB, `{"spans":[{"text":"...","category":"..."}]}` 또는 배열)으로 로컬 에이전트가 파악한 문맥 개체를 받아 Aho-Corasick으로 문서 전체에 매칭·병합한다(긴 스팬 우선, 동률 시 정형 탐지 우선).
   - 동일 문서 전체(표·시트·슬라이드·내장 인보이스 XML·탐지된 `PERSON` 뒤 괄호 병기 영문 별칭)에서 동일 개체에 동일한 플레이스홀더(`[PERSON_1]`, `[ORG_1]` 등)를 부여한다.
3. **비덮어쓰기 출력 및 메타데이터 요약**
   - 출력 파일은 기본으로 `create_new(true)` + Unix `0o600` 권한으로 생성해 기존 파일을 덮어쓰지 않으며, `--overwrite` 지정 시에도 입력 파일 및 `--spans` 파일과 동일한 경로는 거부하고 임시 파일 스테이징 후 원자적 `rename`으로 교체한다.
   - `--json`은 문서 본문과 탐지된 PII 값 없이 메타데이터(`input_format`, `output_format`, `encoding`, `output_path`, `counts`, `total_masked`)만 stdout에 출력한다(`output_path`는 선택된 경로를 반영). `extract --json`은 `-o <path>`를 필수로 요구한다.
4. **표준 Agent Skill 제공**
   - `skills/masking/SKILL.md`로 Pi 등 로컬 에이전트가 `extract` → `mask --spans-stdin` 2단계 워크플로와 원본 보호·PII 비노출 규칙을 따를 수 있게 한다.
5. **단방향 처리(복원 미지원)**
   - 원본↔플레이스홀더 매핑은 실행 중 메모리에만 유지하고 종료 시 폐기한다.

### Non-functional

- **완전 오프라인 · 경량 단일 바이너리**: `axum`, `reqwest`, `tokio` 없이 순수 동기 Rust 바이너리로 빌드한다.
- **Fail-closed**: 잘못된 `--spans` JSON, 크기 초과, 암호화/손상/스캔 문서, 예산 초과 시 부분 출력 파일을 남기지 않고 비정상 종료 코드(`1`: 런타임/포맷/I/O 오류, `2`: CLI 사용법 오류)로 종료한다.
- **격리 PDF 워커**: PDF 추출은 `masking --extract-worker pdf` 서브프로세스에서 `env_clear()` 및 하드 타임아웃(`PDF_WORKER_TIMEOUT_SECS`, 기본 15초)으로 실행한다.

## Interfaces, data, and dependencies

- **환경변수**: `MASKING_REGIONS` (기본 `KR`), `MAX_INPUT_BYTES` (기본 `10485760`, `MAX_UPLOAD_BYTES` 폴백), `PDF_WORKER_TIMEOUT_SECS` (기본 `15`).
- **종료 코드**: `0` 성공 · `1` 런타임/포맷/I/O 오류 · `2` CLI 사용법 오류.
- **주요 Rust 크레이트**: `serde`, `serde_json`, `regex`, `aho-corasick`, `encoding_rs`, `csv`, `zip`, `quick-xml`, `mail-parser`, `lopdf`, `flate2`, `thiserror`.

## Acceptance criteria

- [x] `masking mask`가 17개 포맷·6종 인코딩 문서를 오프라인으로 마스킹하고 `--spans`/`--spans-stdin` 문맥 개체를 일관된 플레이스홀더로 병합한다.
- [x] `masking extract`가 오프라인으로 DOCX/HWPX/CP949/PDF 텍스트를 추출한다.
- [x] `masking --extract-worker pdf`가 실제 서브프로세스로 동작하며 암호화·스캔 PDF를 fail-closed 거부한다.
- [x] `--json` 출력 및 오류 메시지에 문서 본문·탐지 PII 값이 포함되지 않는다.
- [x] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `docker run --network none`, `scripts/policy.py`, `scripts/comment_ratchet.py`, `scripts/tests`가 모두 통과한다.
