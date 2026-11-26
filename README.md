# RENAT : GENESIS

**프리셋을 공유하는 악기가 아니라 종을 공유하는 악기.**

GENESIS는 인공생명, 진화형 DSP, 자기개선 탐색을 결합하는 독립 VST3 신디사이저 프로젝트다. 생명체의 유전자는 실행 가능한 DSP 및 행동 그래프이며, 생태계의 번식·공생·변이가 음향 구조를 변화시킨다. 사용자 선택과 독립적인 음향 발견을 모두 지원한다.

## 문서
- [제품 비전 및 기술 설계 v0.1](docs/GENESIS_DESIGN_SPEC.md) — 전체 원문, 기술 설계, P0–P6 로드맵, 수용 기준 및 선행 연구.
- [개발 에이전트 지침](AGENTS.md) — Claude Code/Codex 등의 작업 및 검증 원칙.

## 목표
- 일반 DAW(Ableton Live 등)에서 Renat Table 또는 인터넷 없이 독립적으로 연주 가능한 VST3 instrument.
- Renat Table에서 같은 DSP 코어와 실제 생성 구조를 활용하는 양방향 호환. 본체 저장소: [creative-workstation](https://github.com/ronarkim-max/creative-workstation).
- 타입 안전한 유전자 구조 변이·교배, 생태 규칙 진화, 다양성 탐색, 탐색 전략 자체의 자기개선.
- 세대별 계보, 종 공유, Freeze, 재현 가능한 프로젝트 상태, 인간의 직접 편집 및 채택/되돌리기.

## 상태
2026-11-27: 초기 설계 명세를 저장한 단계. 코드, VST3 빌드, DAW 호환 및 청취 검증은 아직 수행하지 않았다. 제품명·스택·수치·라이선스는 확정 전 제안이다.

첫 구현은 P0: 호스트 독립 DSP 그래프, MIDI voice, deterministic offline WAV 렌더의 수직 경로. P1에서 실제 VST3 실행을 검증한다. Renat 본체 변경은 별도 승인 및 PR로 진행한다.
