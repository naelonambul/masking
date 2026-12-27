# Intent

Record agreed product outcomes directly. Label assumptions and unresolved owner decisions; do not turn a suggestion into an accepted requirement.

## Problem

프론티어 LLM이나 외부 공유 경로에 업무·개인 문서를 올릴 때 한국 실정에 맞는 개인정보·민감정보가 섞여 있어 원본을 그대로 전송하기 어렵다. 또한 로컬 에이전트(Pi 등)가 다양한 오피스·공공·PDF 문서의 개인정보를 안전하게 마스킹하거나 텍스트를 추출할 수 있는 일관된 CLI 도구가 필요하다.

## Proposed outcome

로컬 LLM을 활용하는 순수 Rust CLI 및 표준 Agent Skill(`skills/masking/SKILL.md`)을 제공한다. 사용자 또는 로컬 에이전트가 CLI로 문서를 지정하면, 로컬 LLM(OpenAI 호환 API)과 12개 경제권 정형 탐지기를 결합해 문서의 로직과 구조는 유지하면서 개인정보만 일관된 플레이스홀더로 마스킹한 새 파일을 생성하며, `extract` 명령으로 오프라인 텍스트 추출도 수행한다.

## Affected users and systems

- **주 사용자**: 개인 소유자 및 소유자가 허용한 로컬 AI 에이전트(Pi, Codex 등).
- **내부 시스템**: 단일 Rust CLI 바이너리(`masking`), 재사용 가능한 `pipeline` 라이브러리, 표준 Agent Skill(`skills/masking/SKILL.md`).
- **로컬 연동 대상**: OpenAI 호환 API를 제공하는 로컬 LLM 런타임(Local AI Hub, llama-server, Ollama, LM Studio, vLLM 등) 및 선택적 로컬 `ocr-bridge/`.

## Constraints

- **로컬 기본 처리**: 기본 설정(`ALLOW_REMOTE_LLM=false`)은 루프백 LLM 엔드포인트만 허용하며, 명시적 허용 플래그(`ALLOW_REMOTE_LLM=true` / `ALLOW_CONTAINER_NET=true`) 없이 외부 호스트로 전송하지 않는다.
- **구현 언어**: 대용량 문서와 안전한 메모리 처리를 위해 **Rust** 단일 바이너리로 구현한다.
- **단방향 마스킹 및 비덮어쓰기**: 원본 파일을 절대 덮어쓰지 않으며, 마스킹 매핑 영구 보관 및 언마스킹은 제공하지 않는다.
- **에이전트 친화적 요약 인터페이스**: `--json` 요약 출력과 오류 메시지에 문서 본문·탐지 PII 값·API 키를 출력하지 않는다(`output_path`는 지정 경로를 그대로 표시하므로 파일명 자체에 PII가 있으면 익명 `-o` 경로를 지정한다).

## Out of scope

- 내장 HTTP 웹 서버, 브라우저 UI, 다중 테넌트 SaaS, 회원 가입/결제.
- 프론티어 LLM API 자동 전송 및 마스킹 매핑 영구 저장·언마스킹.
- 레거시 OLE2 바이너리(`.hwp`, `.doc`, `.xls`) 및 암호화 문서 복호화.

## Success criteria

- `masking mask <input> --json`으로 17개 문서 포맷과 6종 인코딩의 개인정보를 일관된 플레이스홀더로 마스킹해 원본을 건드리지 않고 새 파일로 저장할 수 있다.
- `masking extract <input>`으로 LLM 호출 없이 오프라인 텍스트/Markdown을 추출할 수 있다.
- Pi 같은 `SKILL.md` 지원 에이전트가 `skills/masking/SKILL.md`를 통해 도구를 정확히 호출하고 원문 PII를 노출하지 않는다.
- 원본 문서와 민감정보 매핑은 프로세스 종료 시 즉시 메모리에서 폐기된다.

## Open questions

현재 CLI + Agent Skill 전환을 막는 미결 제품 질문은 없다. (2026-12-27 소유자 결정으로 웹 서버를 제거하고 CLI + Skill 전용으로 전환함.)
