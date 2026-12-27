# Intent

Record agreed product outcomes directly. Label assumptions and unresolved owner decisions; do not turn a suggestion into an accepted requirement.

## Problem

프론티어 LLM이나 외부 공유 경로에 업무·개인 문서를 올릴 때 한국 실정에 맞는 개인정보·민감정보가 섞여 있어 원본을 그대로 전송하기 어렵다. 또한 로컬 에이전트(Pi 등)가 오피스·공공·PDF 문서의 텍스트를 안전하게 추출하고, 정형 탐지기와 에이전트가 찾은 문맥 개체를 결합해 문서 구조를 깨지 않고 일관되게 마스킹할 수 있는 무네트워크 CLI 도구가 필요하다.

## Proposed outcome

네트워크·LLM 호출을 포함하지 않는 **100% 오프라인 순수 Rust CLI 및 표준 Agent Skill(`skills/masking/SKILL.md`)**을 제공한다. `masking extract`로 17개 포맷·6종 인코딩 문서를 오프라인 추출하고, `masking mask`로 12개 경제권 정형 탐지기와 선택적 `--spans`/`--spans-stdin` 문맥 개체를 병합해 일관된 플레이스홀더로 치환한 새 파일을 생성한다.

## Affected users and systems

- **주 사용자**: 개인 소유자 및 소유자가 격리 환경에서 실행하는 로컬 AI 에이전트(Pi 등).
- **내부 시스템**: 단일 무네트워크 Rust CLI 바이너리(`masking`), 재사용 가능한 동기 `pipeline` 라이브러리, 표준 Agent Skill(`skills/masking/SKILL.md`).

## Constraints

- **완전 오프라인 · 무네트워크**: 바이너리 내부에 HTTP 클라이언트, LLM API 호출, 외부 네트워크 의존성을 두지 않는다.
- **구현 언어**: 낮은 메모리 점유와 빠른 실행을 위해 **Rust** 동기 단일 바이너리로 구현한다.
- **단방향 마스킹 및 비덮어쓰기**: 원본 파일과 `--spans` 입력 파일을 절대 덮어쓰지 않으며, 마스킹 매핑 영구 보관 및 언마스킹은 제공하지 않는다.
- **에이전트 친화적 요약 인터페이스**: `--json` 요약 출력과 오류 메시지에 문서 본문과 탐지된 PII 값을 출력하지 않는다(`output_path`는 지정 경로를 반영하므로 파일명에 PII가 있으면 익명 `-o` 경로를 지정한다).

## Out of scope

- 내장 HTTP 웹 서버, 브라우저 UI, LLM API 클라이언트, OCR HTTP 브리지.
- 마스킹 매핑 영구 저장 및 언마스킹.
- 레거시 OLE2 바이너리(`.hwp`, `.doc`, `.xls`), 스캔 PDF OCR, 암호화 문서 복호화.

## Success criteria

- `masking mask <input> --regions KR [--spans-stdin] --json`으로 17개 포맷·6종 인코딩 문서의 정형/문맥 개인정보를 일관된 플레이스홀더로 마스킹해 원본을 건드리지 않고 새 파일로 저장한다.
- `masking extract <input>`으로 오프라인에서 DOCX/HWPX/XLSX/PPTX/PDF/CP949 텍스트를 추출한다.
- Pi 같은 `SKILL.md` 지원 로컬 에이전트가 `skills/masking/SKILL.md`를 통해 2단계(`extract` → `mask --spans-stdin`)로 문맥 PII까지 누출 없이 마스킹한다.
- `--network none` 격리 환경에서 정상 동작한다.

## Open questions

현재 순수 오프라인 CLI + Agent Skill 전환을 막는 미결 제품 질문은 없다. (2026-12-27 소유자 결정으로 웹 서버와 LLM/OCR 네트워크 계층을 모두 제거하고 순수 오프라인 로컬 CLI + Skill로 확정함.)
