# masking

> [English Documentation (README.md)](README.md)

네트워크와 외부 의존성이 전혀 없는 **100% 오프라인 순수 Rust CLI 및 Agent Skill**(`skills/masking/SKILL.md`)입니다. 17개 문서 포맷에서 UTF-8 텍스트/Markdown을 오프라인 추출하고, 12개 글로벌 경제권의 정형 개인정보(주민번호·전화번호·이메일·카드·사업자번호·IBAN 등)를 결정적으로 마스킹하며, 로컬 에이전트(Pi 등)가 찾아낸 문맥 개체(성명·기관·주소 등)를 `--spans` / `--spans-stdin`으로 넘겨받아 문서 전체를 일관된 플레이스홀더로 치환합니다.

## 주요 기능

- **완전 오프라인 · 무네트워크 바이너리**: HTTP 서버, LLM 클라이언트, 네트워크 크레이트, API 키가 모두 없습니다. `docker run --network none` 환경에서도 그대로 동작합니다.
- **12개 경제권 정형 탐지기 + `GLOBAL`**: 공통 `EMAIL`·Luhn 검증 `CARD`가 항상 동작하며, 선택 경제권 모듈(`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`)의 체크섬/형식 규칙을 적용합니다.
- **에이전트 문맥 개체 병합 (`--spans` / `--spans-stdin`)**: 로컬 에이전트가 파악한 문맥 개체 JSON(`{"spans":[{"text":"...","category":"..."}]}` 또는 배열, 최대 4 MiB)을 정형 탐지 결과와 병합해 문서 전체에 일관된 플레이스홀더(`[PERSON_1]`, `[ORG_1]`, `[RRN_1]` 등)를 부여하고, 탐지된 `PERSON` 뒤의 괄호 병기 영문 별칭도 함께 치환합니다.
- **17개 문서 포맷 및 6종 텍스트 인코딩 (`UTF-8` + 레거시 5종)**:
  - 텍스트/데이터: `.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.xml`, `.yaml` (`.log` 포함; JSON/XML/CSV/TSV 구문 안전 마스킹, `UTF-8`·`CP949/EUC-KR`·`Shift_JIS`·`GB18030`·`Windows-1252`·`Windows-1256`)
  - 순수 Rust 오피스·공공·이메일 컨테이너: `.docx`, `.hwpx`(한국 공공), `.odt`, `.xlsx`, `.ods`, `.pptx`, `.odp`, `.ofd`(중국 공공), `.eml` → 정규화 UTF-8 `.md`
  - 격리 워커 기반 디지털 `.pdf` 및 하이브리드 `PDF/A-3` 인보이스 `.pdf` → 정규화 UTF-8 `.md`
- **Fail-Closed 보안 설계**: ZIP/XML/셀/페이지 리소스 예산, 격리 PDF 워커(`masking --extract-worker pdf`, `env_clear()`, 기본 15초 타임아웃), `create_new` 비덮어쓰기 저장(`0o600`, `--overwrite` 시 임시 파일 스테이징 후 원자적 교체), `--json` 메타데이터 요약(본문·탐지 PII 값 비출력, `output_path`는 지정 경로 반영).
- **Agent Skill 기본 포함**: Pi 등 `SKILL.md` 지원 로컬 에이전트가 즉시 발견해 호출할 수 있는 [표준 스킬 (`skills/masking/SKILL.md`)](skills/masking/SKILL.md)을 함께 제공합니다.

## 빠른 시작

### 1. 빌드

```sh
cargo build --release --locked
```

### 2. 문서 마스킹 (정형 규칙 단독 실행)

```sh
./target/release/masking mask ./계약서.hwpx --regions KR --json
```

기존 파일을 덮어쓰지 않고 `./계약서.masked.md`를 생성하며, stdout에는 본문·탐지 PII 없이 메타데이터 JSON(`input_format`, `output_format`, `encoding`, `output_path`, `counts`, `total_masked`)만 출력합니다.

### 3. 로컬 에이전트 문맥 개체 병합 (`--spans-stdin` / `--spans`)

```sh
# 1단계: 오프라인으로 UTF-8 Markdown 추출
./target/release/masking extract ./계약서.hwpx

# 2단계: 로컬 에이전트가 파악한 문맥 개체(성명·기관·주소 등)를 stdin으로 전달
./target/release/masking mask ./계약서.hwpx --regions KR --spans-stdin --json <<'EOF'
{"spans":[{"text":"홍길동","category":"PERSON"},{"text":"테스트주식회사","category":"ORG"}]}
EOF
```

### 4. 오프라인 추출 및 포맷/권역 조회

```sh
# DOCX/HWPX/XLSX/PDF/CP949 텍스트를 파일로 추출
masking extract ./계약서.hwpx -o ./계약서.md --json

# 지원 포맷·인코딩·경제권 목록 조회
masking formats --json
masking regions --json
```

## 환경변수 설정

CLI 옵션(`--regions`, `--encoding`, `--spans`, `--spans-stdin`, `-o`, `--stdout`, `--overwrite`, `--json`)이 실행별 동작을 제어하며 `--regions`는 `MASKING_REGIONS`를 덮어씁니다.

| 변수 | 기본값 | 설명 |
|---|---|---|
| `MASKING_REGIONS` | `KR` | 기본 경제권 모듈 (`KR`, `US`, `JP`, `CN`, `EU`, `UK`, `SEA`, `GCC`, `IN`, `CA`, `AU`, `LATAM`, `all`, `none`) |
| `MAX_INPUT_BYTES` | `10485760` | 최대 입력 파일 크기(10 MiB; 미설정 시 `MAX_UPLOAD_BYTES` 폴백) |
| `PDF_WORKER_TIMEOUT_SECS` | `15` | 격리 PDF 추출 워커 타임아웃(초) |

## 검증 요약

- **자동화 검증**: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (**82개 통과**: 단위 65개 + CLI/PDF 워커 통합 17개), `docker build` + `docker run --network none`, 저장소 정책 검사(`scripts/policy.py`, `scripts/comment_ratchet.py`, **66개 테스트**) 모두 PASS.

상세 내용은 [docs/verification-report.md](docs/verification-report.md)를 참고하세요.

## 상세 문서

- [Agent Skill (`skills/masking/SKILL.md`)](skills/masking/SKILL.md)
- [아키텍처 및 보안 설계](docs/architecture.md)
- [12개 경제권 및 지원 포맷 레퍼런스](docs/regions-and-formats.md)
- [검증 및 실측 리포트](docs/verification-report.md)
- [제품 의도 (intent.md)](intent.md) · [명세서 (spec.md)](spec.md) · [결정 기록 (DECISIONS.md)](DECISIONS.md)
- [저장소 규칙](AGENTS.md) · [호스트 설정](docs/host-setup.md) · [리뷰 가이드](REVIEW.md) · [출처](docs/attribution.md)
