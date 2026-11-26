# RENAT : GENESIS

**프리셋을 공유하는 악기가 아니라 종을 공유하는 악기.**

GENESIS는 인공생명, 진화형 DSP, 자기개선 탐색을 결합하는 독립 VST3 신디사이저 프로젝트다. Linux VST3 개발판은 Duet과 서로 다른 여섯 생태계를 연주한다. 개체 사이의 신호 전달, 타입을 검사하는 그래프 교배, 편집된 생태계의 프로젝트 복원을 지원한다.

## 실험 악기 0.3

[Linux x86_64 VST3 다운로드](docs/acceptance/synthesis/Genesis-0.3-Linux-x86_64.zip) · [실제 플러그인 화면](docs/acceptance/synthesis/views/tidal-choir.png)

같은 MIDI 키보드에서 합성법과 생태계를 바꾸고, Shape와 Coupling으로 발음과 개체 간 변조를 조작한다. Parent/Offspring은 선택한 생태계의 두 구조를 비교한다. 새 세대를 만들려면 Breed를 누르고, 준비되면 Adopt child를 누른다. Undo로 직전 생태계를 복원한다. 각 데모는 SDK 호스트에 실제 플러그인을 로드해 연주한 파일이다.

| 패치 | 실제 연주 |
|---|---|
| Alloy Strike | [FLAC](docs/acceptance/synthesis/01-alloy-strike.flac) · [MIDI](docs/acceptance/synthesis/01-alloy-strike.mid) |
| Grain Veil | [FLAC](docs/acceptance/synthesis/02-grain-veil.flac) · [MIDI](docs/acceptance/synthesis/02-grain-veil.mid) |
| Rift Bass | [FLAC](docs/acceptance/synthesis/03-rift-bass.flac) · [MIDI](docs/acceptance/synthesis/03-rift-bass.mid) |
| Feedback Bloom | [FLAC](docs/acceptance/synthesis/04-feedback-bloom.flac) · [MIDI](docs/acceptance/synthesis/04-feedback-bloom.mid) |
| Prism Lead | [FLAC](docs/acceptance/synthesis/05-prism-lead.flac) · [MIDI](docs/acceptance/synthesis/05-prism-lead.mid) |
| Tidal Choir | [FLAC](docs/acceptance/synthesis/06-tidal-choir.flac) · [MIDI](docs/acceptance/synthesis/06-tidal-choir.mid) |

편집 가능한 전체 생태계와 새 자식을 VST3 프리셋으로 만들 수 있다. 같은 경로로 다시 저장하면 출력 파일을 보호하기 위해 오류를 반환한다.

```sh
cargo build --release -p genesis-cli
target/release/genesis-cli patch export 1 > alloy.json
target/release/genesis-cli patch breed alloy.json 42 alloy-child.json
target/release/genesis-cli preset pack alloy-child.json alloy-child.vstpreset
target/release/genesis-cli preset unpack alloy-child.vstpreset reopened.json
```

[현재 수용 결과](docs/acceptance/synthesis/README.md) · [개발 방향과 연구 근거](docs/ADR/0004-synthesis-ecosystems.md)


## 문서
- [제품 비전 및 기술 설계 v0.1](docs/GENESIS_DESIGN_SPEC.md) — 전체 원문, 기술 설계, P0–P6 로드맵, 수용 기준 및 선행 연구.
- [개발 에이전트 지침](AGENTS.md) — Claude Code/Codex 등의 작업 및 검증 원칙.

## 목표
- 일반 DAW(Ableton Live 등)에서 Renat Table 또는 인터넷 없이 독립적으로 연주 가능한 VST3 instrument.
- Renat Table에서 같은 DSP 코어와 실제 생성 구조를 활용하는 양방향 호환. 본체 저장소: [creative-workstation](https://github.com/ronarkim-max/creative-workstation).
- 타입 안전한 유전자 구조 변이·교배, 생태 규칙 진화, 다양성 탐색, 탐색 전략 자체의 자기개선.
- 세대별 계보, 종 공유, Freeze, 재현 가능한 프로젝트 상태, 인간의 직접 편집 및 채택/되돌리기.

## GENESIS 듀엣 악기

![공식 Linux VST3 호스트에서 연 GENESIS 에디터](docs/acceptance/instrument/editor.png)

MIDI 코드를 유지한 채 **Coupling**을 올리면 위상 변조 종과 링 변조 종이 직전 샘플의 출력을 주고받으며 서로의 음색을 바꾼다. **Parent / Offspring**은 링 변조기의 사인파 소스를 다른 종의 PM 서브그래프로 교체한다. 부모와 자식을 함께 준비해 건반을 유지한 상태에서도 8 ms로 크로스페이드한다. **Blend**는 두 종의 출력 밸런스, **Output**은 전체 레벨이다.

실제 VST3에서 4마디를 연주한 [8.5초 무손실 데모](docs/acceptance/instrument/duet.flac)를 들을 수 있다. VST3에는 그래프 두 개와 교배 규칙이 내장된다. [빌드·설치·호스트 검증](plugin/vst3/README.md), [구현 결정 및 라이선스](docs/ADR/0003-duet-instrument.md), [수용 조건 기록](docs/acceptance/STATUS.md)을 참조한다.

실제 자식 그래프를 JSON으로 열어 편집할 수 있다. 아래 명령은 새 파일명을 사용한다. 단독 CLI 렌더에서 이웃 종의 신호는 0이다. 플러그인의 공생 환경 전체를 들으려면 VST3 데모를 사용한다.

```sh
cargo run -q -p genesis-cli -- species offspring > child.json
cargo run -q -p genesis-cli -- validate child.json
cargo run --release -q -p genesis-cli -- render --genome child.json --events fixtures/events/chord.json --out artifacts/child.wav
```

## P0 오프라인 DSP 실행

Rust 1.85.1, Bash, Python 3 환경에서 다음 명령으로 두 레퍼런스 패치의 WAV와 검증 결과를 생성한다.

```sh
bash scripts/p0-smoke.sh
```

기본 출력은 `artifacts/p0.*`의 새 디렉터리에 저장한다. 두 WAV는 48 kHz, 16-bit stereo PCM이다. 두 채널은 패치에서 같은 출력을 참조한다. 개별 그래프 검증과 렌더는 다음과 같이 실행한다.

```sh
cargo run -p genesis-cli -- validate fixtures/genomes/fm.json
cargo run --release -p genesis-cli -- render --genome fixtures/genomes/fm.json --events fixtures/events/chord.json --seed 42 --sample-rate 48000 --out artifacts/fm.wav
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
```

`fixtures/genomes/`의 JSON에서 연산자와 연결을 편집할 수 있다. `fixtures/events/`는 MIDI 노트 이벤트를 절대 샘플 위치로 기록한다. 검증 결과와 단계별 진행 상태는 [수용 조건](docs/acceptance/STATUS.md)에 기록한다.
