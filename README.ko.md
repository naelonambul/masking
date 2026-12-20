# masking

> [English Documentation (README.md)](README.md)

프론티어 AI 모델(ChatGPT, Claude, Gemini 등)에 민감한 문서를 그대로 올리기 어려울 때, 로컬 LLM과 경제권별 정형 탐지기로 개인정보·민감정보만 마스킹하고 **문서의 로직과 구조는 그대로 보존한 파일**을 다운로드할 수 있는 Rust 기반 개인용 마스킹 서버입니다.

## 주요 기능

- **단방향 로컬 마스킹**: 원본 문서와 개인정보 매핑은 처리 중에만 메모리에 유지하고 완료·실패 시 즉시 폐기합니다(디스크 영구 저장·언마스킹 없음).
- **하이브리드 탐지 (로컬 LLM + 정형 체크섬/형식 규칙)**: 로컬 LLM JSON 스팬 추출과 **12개 글로벌 경제권 모듈**(`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`) + 공통 `GLOBAL`(`EMAIL`, Luhn 검증 `CARD`)을 결합합니다.
- **문서 단위 일관된 플레이스홀더**: 동일 텍스트 개체는 청크·표·시트·슬라이드·내장 인보이스 XML 전체에서 같은 플레이스홀더(`[PERSON_1]`, `[ORG_1]`, `[IBAN_1]` 등)로 치환되어 프론티어 모델이 문서의 논리 맥락을 유지할 수 있습니다.
- **17개 문서 포맷 및 6종 텍스트 인코딩 (`UTF-8` + 레거시 5종)**:
  - 텍스트/데이터: `.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.xml`, `.yaml` (`.log`는 일반 텍스트로 처리; JSON/XML/CSV 구문 안전 마스킹, `UTF-8` 및 `CP949/EUC-KR`·`Shift_JIS`·`GB18030`·`Windows-1252`·`Windows-1256`)
  - 순수 Rust 오피스·공공·이메일 컨테이너: `.docx`, `.hwpx`(한국 공공), `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`(중국 공공), `.eml` → 정규화 `.md` 출력
  - 격리 워커 기반 디지털 `.pdf` 및 내장 인보이스 XML 포함 `.pdf` → 정규화 `.md` 출력
- **Fail-Closed 보안 설계**: 기본 루프백 LLM 엔드포인트 강제(`ALLOW_REMOTE_LLM=true` 명시 시에만 원격 허용), ZIP/XML/셀/페이지 리소스 예산, 별도 격리 PDF 워커 프로세스(`masking --extract-worker pdf`), 익명 다운로드 파일명(`masked-<id>.<ext>`), 로그 PII 비노출.
- **내장 웹 UI**: 단일 바이너리에 내장된 영문 기본 + `EN / 한국어` 전환 UI.

## 빠른 시작

### 1. 로컬 LLM 연동 (`llama.cpp`, Ollama, LM Studio, vLLM)

```sh
LLM_BASE_URL=http://127.0.0.1:11434/v1 \
LLM_MODEL=qwen2.5:14b \
cargo run
```

브라우저에서 `http://127.0.0.1:8080`을 엽니다. 로컬 LLM이 같은 네트워크의 다른 워크스테이션에서 실행 중이라면 SSH 포트 포워딩(`ssh -N -L 127.0.0.1:18081:127.0.0.1:8081 <host>`) 후 `LLM_BASE_URL=http://127.0.0.1:18081/v1`로 연결하면 루프백 전용 정책을 그대로 유지할 수 있습니다.

### 2. OpenAI Responses API 연동 (테스트·합성 데이터 전용, 원격 명시 허용)

> **테스트 전용**: 실제 민감 문서를 원격 API로 전송하지 말고, 합성 테스트 데이터 검증 용도로만 사용하세요.

```sh
ALLOW_REMOTE_LLM=true \
LLM_API_MODE=responses \
LLM_BASE_URL=https://api.openai.com/v1 \
LLM_MODEL=gpt-6-luna \
LLM_API_KEY="$OPENAI_API_KEY" \
cargo run
```

### 3. Docker Compose 실행 (서버 단독 또는 로컬 GPU OCR 통합)

```sh
# 마스킹 서버 단독 (127.0.0.1:8080에만 노출, 호스트 LLM은 host.docker.internal 연결)
docker compose up --build -d

# 로컬 GPU OCR 브리지까지 한 번에 실행 (PaddleOCR-VL-1.8-GGUF)
OCR_ENABLED=true OCR_MODELS_DIR=/path/to/PaddleOCR-VL-1.8-GGUF docker compose --profile ocr up --build -d

# 또는 네이티브로 OCR 브리지만 별도 실행 (ocr-bridge/compose.yml도 지원)
python ocr-bridge/ocr_bridge.py
```

## 환경변수 설정

| 변수 | 기본값 | 설명 |
|---|---|---|
| `MASKING_BIND_ADDR` | `127.0.0.1:8080` | HTTP 바인드 주소 (평문 HTTP; 비루프백 사용 시 TLS/Tailscale 및 `MASKING_ACCESS_TOKEN` 병용 권장) |
| `MASKING_ACCESS_TOKEN` | *(미설정)* | 설정 시 `/api/*` 요청에 Bearer 또는 `X-Access-Token` 인증 강제 |
| `LLM_BASE_URL` | `http://127.0.0.1:11434/v1` | OpenAI 호환 API 주소 (기본 루프백 전용) |
| `ALLOW_REMOTE_LLM` | `false` | `true` 설정 시 비루프백 `LLM_BASE_URL` 허용 |
| `ALLOW_CONTAINER_NET` | `false` | Docker 브리지용 단일 라벨 서비스 DNS 및 `host.docker.internal` 허용 |
| `LLM_MODEL` | `qwen2.5:14b` | 모델 식별자 |
| `LLM_API_MODE` | `chat` | API 모드: `chat` (`/chat/completions`) 또는 `responses` (`/responses`) |
| `LLM_API_KEY` | *(미설정)* | LLM 엔드포인트용 선택 API 키 |
| `LLM_TIMEOUT_SECS` | `120` | LLM 요청별 타임아웃(초) |
| `CHUNK_MAX_CHARS` | `3000` | 기본 청크당 최대 문자 수 (양쪽 최대 64자 오버랩 컨텍스트 별도) |
| `MAX_UPLOAD_BYTES` | `10485760` | 최대 업로드 크기(10 MiB) |
| `MASKING_REGIONS` | `KR` | 기본 경제권 모듈 목록 (`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`, `none`; 업로드별 변경 가능) |
| `JOB_TTL_SECS` | `1800` | 완료된 마스킹 결과 메모리 보관 시간(초) |
| `MAX_CONCURRENT_JOBS` | `2` | 최대 동시 마스킹 작업 수 |
| `OCR_ENABLED` | `false` | `.png`/`.jpg`/`.webp` 및 스캔 PDF(최대 20페이지, 첨부 없음) 로컬 OCR 활성화 (`OCR_BASE_URL`·`LLM_BASE_URL` 모두 루프백 강제) |
| `OCR_BASE_URL` | `http://127.0.0.1:8083` | 로컬 `ocr-bridge/` 루프백 주소 |
| `OCR_TIMEOUT_SECS` | `600` | 로컬 OCR 브리지 요청 타임아웃(초) |

## 검증 요약

- **자동화 검증**: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (**107개 통과**: 단위 80개 + HTTP/서브프로세스 통합 27개), 저장소 정책 검사(`scripts/policy.py`, `scripts/comment_ratchet.py`, 66개 테스트) 모두 PASS.
- **실제 로컬 LLM 실측**: RTX 3090 24 GiB 워크스테이션의 `llama.cpp` (`Muse-Glimmer-1.5-30B-UD-Q4_K_XL` + `DFlash-2`)와 SSH 루프백 터널로 연결해 **12개 경제권 전체 실측 완료** — **12/12 개인정보 누출 0건** (`1.81s~4.13s`).
- **실제 OpenAI Responses API 실측**: `LLM_API_MODE=responses` (`gpt-6-luna`) 연동 검증 완료 (`2s`, 누출 0건).

상세 표와 미검증·잔여 한계는 [docs/verification-report.md](docs/verification-report.md)를 참고하세요.

## 상세 문서

- [아키텍처 및 보안 설계](docs/architecture.md)
- [12개 경제권 및 지원 포맷 레퍼런스](docs/regions-and-formats.md)
- [검증 및 실측 리포트](docs/verification-report.md)
- [제품 의도 (intent.md)](intent.md) · [명세서 (spec.md)](spec.md) · [결정 기록 (DECISIONS.md)](DECISIONS.md)
- [저장소 규칙](AGENTS.md) · [호스트 설정](docs/host-setup.md) · [리뷰 가이드](REVIEW.md) · [출처](docs/attribution.md)
