# Specification

Record agreed observable requirements directly. Connect acceptance criteria to user-visible outcomes and meaningful verification; distinguish unverified assumptions and open questions.

## Summary

`masking`은 개인이 로컬 LLM을 이용해 텍스트 문서의 개인정보·민감정보를 마스킹하고, 로직과 구조가 보존된 결과 파일을 다운로드할 수 있게 해 주는 Rust 기반 개인용 마스킹 서버다.

## Requirements

### Functional

1. **문서 업로드 및 다운로드 (Phase 2A~2F 확장)**
   - 사용자는 웹 UI 또는 HTTP API를 통해 텍스트·구조화 문서(`.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.yaml`, `.xml`, `.log`), 개방형 워드프로세서(`.docx`, 한국 공공 `.hwpx`, EU/영국 공공 `.odt`), 스프레드시트(`.xlsx`, `.ods`), 프레젠테이션(`.pptx`, `.odp`), 이메일(`.eml`), 중국 공공/전자영수증(`.ofd`), 디지털 `.pdf` 및 하이브리드 `PDF/A-3`(Factur-X/ZUGFeRD·ZATCA 내장 XML) 문서를 업로드할 수 있다.
   - 텍스트 문서는 `UTF-8`(BOM 포함) 외에 경제권별 레거시 인코딩(`CP949/EUC-KR`, `Shift_JIS`, `GB18030`, `Windows-1252`, `Windows-1256`)을 자동 감지 또는 명시적 `encoding` 옵션으로 디코딩한다.
   - 컨테이너·이메일·PDF 문서(`.docx`, `.hwpx`, `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`, `.eml`, `.pdf`)는 숨은 메타데이터·주석·삭제된 수정 이력·숨겨진 시트/슬라이드·발표자 노트·수식·전송 헤더·미인식 첨부파일을 제외하고 허용된 가시 콘텐츠(및 인식된 하이브리드 인보이스 XML)만 추출해 정규화된 UTF-8 Markdown(`.md`)으로 출력한다. 기본값(`OCR_ENABLED=false`)에서는 스캔 이미지 PDF 및 암호화 PDF를 fail-closed 거부하며, `OCR_ENABLED=true`로 로컬 OCR 브리지(`ocr-bridge/`, Docker 또는 네이티브 루프백 전용)를 명시 활성화한 경우에 한해 `.png`/`.jpg`/`.webp` 이미지와 첨부파일 없는 20페이지 이하 스캔/혼합 PDF를 인메모리 로컬 OCR 후 마스킹한다.
   - 구조화 텍스트(`.json`, `.xml`, `.csv`/`.tsv`)는 마스킹 후에도 유효한 구문(예: JSON 숫자형 식별자 따옴표 치환, XML 이스케이프, CSV 인용/줄바꿈)을 보존한다.
   - 마스킹 처리가 완료되면 원본 파일명의 PII 유출 및 실행 가능 확장자를 방지하기 위해 익명화된 안전한 파일명(`masked-<짧은ID>.<안전한확장자>`)으로 다운로드한다.
2. **로컬 LLM + 정형 정규식 하이브리드 마스킹**
   - 서버는 설정된 OpenAI 호환 로컬 API 엔드포인트(`base_url`, `model`, 선택적 `api_key`)를 호출해 문맥 기반 개인정보·민감정보 스팬(문자열 + 유형)을 JSON으로 추출한다.
   - 동시에 공통(`GLOBAL`: 이메일, 카드번호) 및 12개 주요 경제권별 정형 PII 모듈(`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM` — 확장 가능)에 대한 결정적 정규식/체크섬 보조 탐지기를 병행하여 로컬 LLM의 탐지 누락을 보완한다.
   - 서버 기본 경제권 모듈(`MASKING_REGIONS`, 기본 `KR`) 외에 업로드 요청마다 적용할 경제권 모듈 조합을 선택할 수 있다.
   - 한국 실정에 맞는 주요 개인정보 유형을 지원한다: 성명, 주민등록번호, 외국인등록번호, 전화번호/휴대전화, 이메일, 도로명/지번 주소, 계좌번호, 신용카드번호, 사업자등록번호, 법인등록번호, 운전면허번호, 여권번호, 차량번호, 회사/기관/부서명 등 문맥상 식별 가능한 정보.
3. **문서 로직 및 형식 보존**
   - 동일 문서 내에서 같은 개체(예: 동일 인물, 동일 회사, 동일 계좌)는 동일한 플레이스홀더(예: `[PERSON_1]`, `[ORG_1]`, `[PHONE_1]`)로 일관되게 치환하여 문서의 논리적 흐름과 참조 관계를 유지한다.
   - 마스킹 과정에서 원문의 문장 구조, 코드/마크다운/CSV/JSON 구문, 줄바꿈을 불필요하게 재작성하지 않는다.
4. **대용량 문서 청크 처리 및 비동기 작업 진행률**
   - 로컬 LLM 컨텍스트 길이를 초과하는 문서는 의미 단위(문단/줄 경계)로 분할 처리하며, 청크 간 개체 매핑 컨텍스트를 유지해 문서 전체에서 일관된 플레이스홀더를 부여한다.
   - 업로드는 작업 ID(`job_id`)를 즉시 반환하고 백그라운드에서 청크 단위로 처리하며, 클라이언트는 진행 상태(`queued`, `running`, `completed`, `failed`), 처리된 청크 수/전체 청크 수, 완료 후 다운로드 가능 여부를 조회할 수 있다.
5. **마스킹 요약 리포트(비민감 메타데이터)**
   - 처리 완료 후 UI/응답에서 탐지된 항목 유형별 마스킹 건수(예: 성명 3건, 전화번호 2건)를 확인할 수 있다. 단, 요약이나 로그에 원본 개인정보는 기록하지 않는다.
6. **단방향 처리(복원 미지원)**
   - 원본↔플레이스홀더 매핑은 요청 처리 중에만 메모리에 유지하고 처리 종료 시 폐기한다. 영구 저장소나 언마스킹 엔드포인트는 제공하지 않는다.

### Non-functional

- **성능 및 메모리 안전성**: Rust(`tokio`, `axum` 등) 기반으로 구현하여 대용량 파일·동시 요청·장시간 로컬 LLM 대기 시에도 낮은 메모리 오버헤드와 안정적인 동시성을 유지한다.
- **프라이버시 및 무잔류 원칙**: 원본 문서 내용과 개인정보를 디스크에 영구 저장하거나 로그에 출력하지 않는다.
- **로컬 배포 단순성**: 단일 Rust 바이너리(정적 웹 UI 내장)와 환경변수 또는 설정 파일만으로 실행 가능해야 한다.
- **로컬 LLM 오류 복원력**: 로컬 LLM 타임아웃, 연결 실패, 잘못된 JSON/응답 형식에 대해 명확한 오류 메시지와 재시도/안전 실패(fail-closed: 마스킹 실패 시 원본을 마스킹된 파일로 오인해 반환하지 않음)를 보장한다.

## User experience and behavior

1. 사용자가 브라우저로 개인 마스킹 서버에 접속한다.
2. 파일을 드래그 앤 드롭 또는 선택하여 업로드하고(선택적으로 로컬 LLM 모델/프로필 확인), 마스킹 실행 버튼을 누른다.
3. 처리 진행 상태(청크 진행률 등)가 표시된다.
4. 완료되면 유형별 마스킹 건수 요약과 함께 **마스킹된 파일 다운로드** 버튼이 활성화된다(원할 경우 브라우저에서 마스킹 결과 미리보기 가능).
5. 사용자는 다운로드한 파일을 직접 프론티어 LLM에 업로드한다.

## Architecture and design

- **단일 Rust 서버 (`axum` + `tokio`)**:
  - **Web UI**: 바이너리에 내장된 경량 정적 HTML/CSS/JS(별도 프론트엔드 빌드 없이 단일 바이너리 배포).
  - **Format Adapter Layer (`src/format/`)**: 매직 바이트·패키지 구조 기반 포맷 판별, 공유 리소스 예산(`ExtractBudget`: ZIP 엔트리·압축 해제 바이트·XML 깊이·스프레드시트 셀 수·MIME 파트 수·PDF 200페이지 제한) 적용, 다국어 텍스트 디코딩, CSV/JSON/XML 구문 안전 마스킹, 순수 Rust 기반 `.docx`/`.hwpx`/`.odt`/`.xlsx`/`.ods`/`.pptx`/`.odp`/`.ofd`/`.eml` 추출, 그리고 별도 격리 서브프로세스(`masking --extract-worker pdf`, 하드 타임아웃 강제 종료) 기반 디지털 `.pdf` 및 하이브리드 `PDF/A-3`(Factur-X/ZUGFeRD·ZATCA 내장 XML) → `.md` 추출. 구 OLE2 바이너리(`.hwp`, `.doc`, `.xls`), 스캔 이미지 PDF, 암호화 문서, 미지원 첨부파일은 fail-closed 거부.
  - **Hybrid Masking Engine (스팬 추출 + 결정적 치환)**:
    - 로컬 LLM에게 문서 전체를 재작성시키지 않고 민감정보 스팬(원문 문자열 + 유형)을 구조화된 JSON으로 추출하도록 지시한다.
    - 공통(`GLOBAL`) 및 경제권별 모듈(`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`)의 정형 PII 정규식/체크섬 보조 탐지기 결과를 병합(중복·겹침 해소: 긴 스팬 우선, 정규식 고신뢰 매치 보존)한 뒤, 문서 단위 엔티티 레지스트리를 통해 원문에서 결정적으로 플레이스홀더(`[PERSON_1]`, `[RRN_1]`, `[SSN_1]`, `[IBAN_1]` 등)로 치환한다.
  - **OpenAI-Compatible Client (`reqwest`)**: `POST {base_url}/chat/completions` 호출, 타임아웃·재시도·응답 JSON 검증 및 fail-closed 오류 처리.
  - **Ephemeral Job Store**: 작업 상태, 청크 진행률, 유형별 마스킹 건수, 완료된 마스킹 결과(원본 제외)를 메모리에 짧은 TTL로만 보관하고 만료 시 자동 정리한다.
  - **네트워크 및 접근 제어**: 기본 바인딩은 `127.0.0.1:8080`이며 환경변수로 `0.0.0.0` 등 변경 가능하다. `MASKING_ACCESS_TOKEN`이 설정된 경우 모든 `/api/*` 요청에 `Authorization: Bearer <token>`(또는 `X-Access-Token`) 검증을 강제한다.

## Interfaces, data, and dependencies

- **설정(환경변수)**:
  - `MASKING_BIND_ADDR` (기본값: `127.0.0.1:8080`, 필요 시 `0.0.0.0:8080` 지정 가능 — 비로컬 바인딩 시 평문 HTTP이므로 Tailscale/리버스 프록시 TLS와 `MASKING_ACCESS_TOKEN` 병용 권장)
  - `MASKING_ACCESS_TOKEN` (선택, 설정 시 `/api/*` 엔드포인트에 토큰 인증 강제)
  - `LLM_BASE_URL` (기본값: `http://127.0.0.1:11434/v1`, 기본값으로 루프백 주소만 허용)
  - `ALLOW_REMOTE_LLM` (기본값: `false`, 명시적으로 `true`일 때만 비루프백 `LLM_BASE_URL` 허용)
  - `LLM_MODEL` (기본값: `qwen2.5:14b`)
  - `LLM_API_KEY` (선택, 로컬 런타임이 요구할 때만 사용)
  - `LLM_TIMEOUT_SECS` (기본값: `120`)
  - `CHUNK_MAX_CHARS` (기본값: `3000`)
  - `MAX_UPLOAD_BYTES` (기본값: `10485760` = 10 MiB)
  - `MASKING_REGIONS` (기본값: `KR`, 쉼표로 구분된 경제권 코드 목록: `KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`, 또는 `none`)
  - `JOB_TTL_SECS` (기본값: `1800` = 30분)
  - `MAX_CONCURRENT_JOBS` (기본값: `2`)
  - `OCR_ENABLED` (기본값: `false`, 활성화 시 `OCR_BASE_URL` 및 `LLM_BASE_URL` 모두 루프백 강제)
  - `OCR_BASE_URL` (기본값: `http://127.0.0.1:8083`, 로컬 `ocr-bridge/` 주소)
  - `OCR_TIMEOUT_SECS` (기본값: `600`)
- **HTTP API**:
  - `GET /` — 웹 UI (영문 기본, EN/한국어 전환 지원)
  - `GET /health` — 서버 상태 및 설정된 로컬 LLM 연결 상태 확인
  - `POST /api/mask` — 파일 업로드 및 마스킹 작업 시작
  - `GET /api/jobs/{id}` — 작업 진행 상태 및 유형별 마스킹 건수 조회
  - `GET /api/jobs/{id}/preview` — 완료된 마스킹 결과 미리보기 (`text/plain; charset=utf-8`)
  - `GET /api/jobs/{id}/download` — 완료된 마스킹 결과 파일 다운로드
- **주요 Rust 크레이트 후보**: `tokio`, `axum`, `reqwest`, `serde`, `serde_json`, `regex`, `encoding_rs`, `tracing`, `thiserror`, `uuid`.

## Security, privacy, and policy constraints

- **외부 전송 차단**: 서버는 설정된 로컬 LLM 엔드포인트 외의 외부 호스트로 데이터를 전송하지 않는다. (선택적으로 `LLM_BASE_URL`이 비로컬 주소일 경우 경고 또는 명시적 허용 플래그 요구 검토).
- **로그 비노출**: 요청 본문, 문서 텍스트, 탐지된 원본 PII 문자열은 어떤 로그 레벨에서도 출력하지 않는다.
- **Fail-closed**: 로컬 LLM 호출 실패, 파싱 실패, 타임아웃 시 부분 마스킹 결과를 조용히 반환하지 않고 실패로 처리한다.
- **입력 제한**: 업로드 파일 크기 제한, 바이너리/비텍스트 파일 거부, 파일명 경로 탐색(path traversal) 방지.

## Risks and concerns

- **로컬 LLM 탐지 누락(False Negative)**: 소형 로컬 모델은 비정형 한국어 개인정보나 긴 문맥에서 일부 항목을 놓칠 수 있다. (완화안: 청크 크기 최적화, 한국형 정형 PII 정규식 보조 계층, 결과 미리보기 제공).
- **로컬 LLM 원문 변형**: 생성형 치환 방식 사용 시 코드/표/로직이 변질될 수 있다. (완화안: 스팬 추출 후 결정적 문자열 치환 방식 채택).
- **처리 지연**: 로컬 GPU/CPU 성능에 따라 대용량 문서는 수십 초~수 분 소요될 수 있다. (완화안: 비동기 작업 + 청크 진행률 표시).

## Acceptance criteria

- [ ] 로컬에서 실행 중인 OpenAI 호환 mock 서버 또는 실제 로컬 LLM에 연결해 한국어 샘플 문서를 업로드하고 마스킹된 파일을 다운로드할 수 있다.
- [ ] 동일 문서 내 반복 등장하는 인물·연락처·기관명이 일관된 플레이스홀더(`[PERSON_1]` 등)로 치환되며 원문 구조(줄바꿈/표/JSON/마크다운)가 보존된다.
- [ ] 로컬 LLM이 오류를 반환하거나 응답 파싱에 실패하면 서버가 실패 상태를 반환하며 원본이나 불완전한 결과를 정상 완료로 내보내지 않는다.
- [ ] 로그 출력에 업로드된 원본 개인정보가 포함되지 않음이 자동화 테스트로 검증된다.
- [ ] `cargo test`, `cargo clippy -- -D warnings`, 및 저장소 정책 스크립트(`scripts/policy.py`, `scripts/comment_ratchet.py`)가 모두 통과한다.

## Open questions

현재 1차 구현(MVP)을 막는 미결 질문은 없다. (OQ-1~OQ-4는 2026-12-20 소유자 결정으로 확정됨.)
