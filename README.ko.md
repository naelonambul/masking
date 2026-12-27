# masking

> [English Documentation (README.md)](README.md)

로컬 LLM과 12개 경제권 정형 탐지기를 결합해 문서의 **로직과 구조는 보존하면서 개인정보·민감정보만 마스킹**하거나, 17개 문서 포맷에서 UTF-8 텍스트/Markdown을 오프라인 추출하는 Rust 기반 로컬 CLI 및 Agent Skill(`skills/masking/SKILL.md`)입니다.

## 주요 기능

- **단방향 로컬 마스킹 CLI**: 입력 파일을 메모리에서 처리해 원본을 덮어쓰지 않고 새 파일(`<원본이름>.masked.<확장자>`)로 저장합니다. 원본 PII 매핑은 종료 즉시 폐기되며 로그·요약에 남기지 않습니다.
- **하이브리드 탐지 (로컬 LLM + 정형 체크섬/형식 규칙)**: 로컬 LLM JSON 스팬 추출과 **12개 글로벌 경제권 모듈**(`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`) + 공통 `GLOBAL`(`EMAIL`, Luhn 검증 `CARD`)을 결합합니다.
- **문서 단위 일관된 플레이스홀더**: 동일 개체(탐지된 `PERSON` 뒤의 괄호 병기 영문 별칭 포함)는 청크·표·시트·슬라이드·내장 인보이스 XML 전체에서 같은 플레이스홀더(`[PERSON_1]`, `[ORG_1]`, `[IBAN_1]` 등)로 치환됩니다.
- **17개 문서 포맷 및 6종 텍스트 인코딩 (`UTF-8` + 레거시 5종)**:
  - 텍스트/데이터: `.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.xml`, `.yaml` (`.log` 포함; JSON/XML/CSV 구문 안전 마스킹, `UTF-8`·`CP949/EUC-KR`·`Shift_JIS`·`GB18030`·`Windows-1252`·`Windows-1256`)
  - 순수 Rust 오피스·공공·이메일 컨테이너: `.docx`, `.hwpx`(한국 공공), `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`(중국 공공), `.eml` → 정규화 `.md` 출력
  - 격리 워커 기반 디지털 `.pdf` 및 하이브리드 인보이스 `.pdf` → 정규화 `.md` 출력
- **오프라인 텍스트 추출 (`masking extract`)**: LLM 호출 없이 동일한 17개 포맷·6종 인코딩·격리 PDF 워커 파이프라인으로 텍스트/Markdown을 추출합니다.
- **Fail-Closed 보안 설계**: 기본 루프백 LLM 강제(`ALLOW_REMOTE_LLM=true` 또는 `ALLOW_CONTAINER_NET=true` 명시 시 예외), ZIP/XML/셀/페이지 리소스 예산, 격리 PDF 워커(`masking --extract-worker pdf`), `create_new` 비덮어쓰기 저장(`0o600`), `--json` 요약에서 본문·탐지 PII 비출력(`output_path`는 지정 경로 반영).
- **Agent Skill 지원**: Pi·Codex 등 `SKILL.md` 지원 에이전트가 바로 호출할 수 있는 [표준 스킬 (`skills/masking/SKILL.md`)](skills/masking/SKILL.md)을 함께 제공합니다.

## 빠른 시작

### 1. 빌드 및 로컬 LLM 마스킹 실행

```sh
cargo build --release --locked

LLM_BASE_URL=http://127.0.0.1:11434/v1 \
LLM_MODEL=qwen2.5:14b \
./target/release/masking mask ./계약서.hwpx --regions KR --json
```

기본으로 `./계약서.masked.md`를 생성하고(기존 파일이 있으면 `--overwrite` 없이 덮어쓰지 않음), stdout에는 본문과 탐지된 PII 원문 없이 메타데이터 JSON(`input_format`, `output_format`, `encoding`, `output_path`, `counts`, `total_masked`, `chunks`)만 출력합니다.

### 2. 오프라인 추출 및 포맷/권역 조회

```sh
# LLM 호출 없이 DOCX/HWPX/XLSX/PDF/CP949 문서 텍스트 추출
masking extract ./계약서.hwpx -o ./계약서.md --json

# 지원 포맷·인코딩·경제권 목록 조회
masking formats --json
masking regions --json
```

### 3. OpenAI Responses API 연동 (테스트·합성 데이터 전용)

> **테스트 전용**: 실제 민감 문서를 원격 API로 전송하지 말고, 합성 테스트 데이터 검증 용도로만 사용하세요.

```sh
LLM_API_KEY="$OPENAI_API_KEY" \
masking mask ./sample.txt \
  --allow-remote-llm \
  --api-mode responses \
  --base-url https://api.openai.com/v1 \
  --model gpt-6-luna \
  --json
```

## 환경변수 설정

CLI 옵션(`--regions`, `--model`, `--base-url`, `--api-mode`, `--allow-remote-llm`, `--allow-container-net`, `--ocr`, `--ocr-base-url`)이 환경변수보다 우선하며, `--encoding`은 CLI 전용 옵션(기본 `auto`)입니다. API 키는 CLI 인자가 아닌 환경변수(`LLM_API_KEY` 또는 `LLM_API_KEY_FILE`)로만 읽습니다.

| 변수 | 기본값 | 설명 |
|---|---|---|
| `LLM_BASE_URL` | `http://127.0.0.1:11434/v1` | OpenAI 호환 API 주소 (기본 루프백 전용; `ALLOW_REMOTE_LLM`/`ALLOW_CONTAINER_NET`로 예외 허용) |
| `ALLOW_REMOTE_LLM` | `false` | 비루프백 `LLM_BASE_URL` 허용 (`OCR_ENABLED=true`일 때는 무시됨) |
| `ALLOW_CONTAINER_NET` | `false` | Docker 단일 라벨 서비스 DNS 및 `host.docker.internal` 허용 |
| `LLM_MODEL` | `qwen2.5:14b` | 모델 식별자 |
| `LLM_API_MODE` | `chat` | API 모드: `chat` (`/chat/completions`) 또는 `responses` (`/responses`) |
| `LLM_API_KEY` | *(미설정)* | LLM 엔드포인트 Bearer API 키 |
| `LLM_API_KEY_FILE` | *(미설정)* | LLM Bearer API 키가 담긴 파일 경로 |
| `LLM_TIMEOUT_SECS` | `120` | LLM 요청 타임아웃(초) |
| `CHUNK_MAX_CHARS` | `3000` | 기본 청크당 최대 문자 수 (양쪽 64자 오버랩 별도) |
| `MAX_INPUT_BYTES` | `10485760` | 최대 입력 크기(10 MiB; 미설정 시 `MAX_UPLOAD_BYTES` 폴백) |
| `MASKING_REGIONS` | `KR` | 기본 경제권 모듈 (`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`, `all`, `none`) |
| `PDF_WORKER_TIMEOUT_SECS` | `15` | 격리 PDF 추출 워커 타임아웃(초) |
| `OCR_ENABLED` | `false` | `.png`/`.jpg`/`.webp` 및 스캔 PDF(최대 20페이지) 로컬 OCR 활성화 |
| `OCR_BASE_URL` | `http://127.0.0.1:8083` | 로컬 `ocr-bridge/` 주소 (루프백 전용; `ALLOW_CONTAINER_NET=true` 시 컨테이너 DNS 허용) |
| `OCR_TIMEOUT_SECS` | `600` | 로컬 OCR 브리지 요청 타임아웃(초) |

## 검증 요약

- **자동화 검증**: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (**92개 통과**: 단위 77개 + CLI/PDF 워커 통합 15개), 저장소 정책 검사(`scripts/policy.py`, `scripts/comment_ratchet.py`, 66개 테스트) 모두 PASS.
- **실제 로컬 LLM 실측**: RTX 3090 24 GiB (`Muse-Glimmer-1.5-30B-UD-Q4_K_XL` + `DFlash-2`)로 **12개 경제권 전체 실측 12/12 통과 (누출 0건, 1.81s~4.13s)**.

상세 내용은 [docs/verification-report.md](docs/verification-report.md)를 참고하세요.

## 상세 문서

- [Agent Skill (`skills/masking/SKILL.md`)](skills/masking/SKILL.md)
- [아키텍처 및 보안 설계](docs/architecture.md)
- [12개 경제권 및 지원 포맷 레퍼런스](docs/regions-and-formats.md)
- [검증 및 실측 리포트](docs/verification-report.md)
- [제품 의도 (intent.md)](intent.md) · [명세서 (spec.md)](spec.md) · [결정 기록 (DECISIONS.md)](DECISIONS.md)
- [저장소 규칙](AGENTS.md) · [호스트 설정](docs/host-setup.md) · [리뷰 가이드](REVIEW.md) · [출처](docs/attribution.md)
