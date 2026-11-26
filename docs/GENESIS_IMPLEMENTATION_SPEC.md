# GENESIS — 구현 명세 및 Codex 실행 계약 v0.1

> 2026-11-27 KST 방향 수정. 연주 화면은 일반 VST 신스의 조작 방식을 따른다. 최신 [Issue #3](https://github.com/ronarkim-max/renat-genesis/issues/3) 및 [W0–W3 아키텍처 결정](ADR/0004-synthesis-ecosystems.md)을 이 문서와 함께 적용한다. 아래 v0.1은 원래 수용 기준과 이력을 보존한다.

- 작성: 2026-11-27
- 제품 정본: [GENESIS_DESIGN_SPEC.md](GENESIS_DESIGN_SPEC.md) 전문. 개발 규칙: [AGENTS.md](../AGENTS.md).
- 상태: 구현 착수용 명세. 아직 소스·빌드·실제 호스트·청취 증거 없음.
- 확정 방향: 인공생명 + 자기개선형 VST, Ableton Live 독립 사용 및 Renat Table 호환. 두 프로그램의 실시간 연결은 필요하지 않다.
- 아래 API, 수치, 파일 배치 및 구현 후보는 설계자의 초기 기술 제안. 사용자 철학과 제품 정본을 변경하지 않으며, 구현 시 ADR 및 측정으로 조정할 수 있다. 라이선스·유료 API·설치·본체 변경·main 병합은 기존 승인 규칙에 따른다.

## 0. Codex의 임무

계획만 보고하고 멈추지 말고 독립 브랜치에서 실제 코드, 실행 가능한 산출물, 검증을 진행한다. P0→P1→P2의 실제 연주 가능한 통합 경로를 우선 만든 후 P3→P4→P5→P6을 의존성 순서에 따라 확장한다. 이번 착수의 첫 완료 기준은 P0이며, 이후 승인된 범위의 독립 작업은 이어서 수행한다. 단계별 실기기/사용자 의존 작업은 BLOCKED로 남기고 진행 가능한 다른 작업을 계속한다. 테스트 실패를 숨기거나 재현 불가능한 데모로 대체하지 않는다.

착수: 현재 git status, branch, HEAD, 원격, 기존 파일과 빌드 도구 확인. AGENTS.md 및 제품 정본 전문 읽기. 사용자 변경 보존. feat/genesis-bootstrap 또는 충돌 없는 동등 이름의 브랜치 생성. 기존 PR이 있다면 중복 작업하지 않는다. 개발 환경 및 실제 호스트 유무를 기록한다.

## 1. 아키텍처와 저장소 경계

첫 단계에서는 Rust workspace 및 작은 genesis-core를 중심으로 시작한다. 불필요한 crate 분할보다 인터페이스 경계를 먼저 고정한다.

```text
crates/genesis-core/src/
  ir/            # Genome, typed graph, validation, canonicalization
  dsp/           # operator registry, compiler, voice engine, renderer
  ecology/       # fixed-step simulation, interactions, life cycle
  evolution/     # mutation, crossover, archive, policies
  state/         # snapshots, migration, species format
crates/genesis-cli/ # render, validate, inspect, benchmark, replay
plugin/vst3/      # host wrapper and editor; P1
integration/renat/ # exchange contract and fixtures; P5
fixtures/         # reference genomes, MIDI/event sequences, corrupt inputs
docs/ADR/         # decisions and licenses
docs/acceptance/  # requirements, evidence, unresolved defects
```

P0에서 필요한 모듈만 생성하고 나머지는 실제 구현 시 추가한다. Core에 호스트 SDK, GUI, filesystem/network dependency를 강제하지 않는다. CLI와 VST3는 동일 compiler/voice engine을 사용하며 별도 DSP 복제 금지.

경계:
- IR: 순수 데이터, 사용자 편집/진화의 실제 원본.
- Compiler: non-RT validation, schedule, buffer allocation, resource bounds, immutable execution plan 생성.
- Audio runtime: preallocated mutable DSP voice state + immutable plan 실행.
- Ecology: fixed tick, sample-clock alignment, bounded command/telemetry.
- Evolution: offline candidate generation/render/evaluation; audio thread와 분리.
- Persistence: versioned project snapshot, global archive/policy isolation.
- Host/UI: 명령 및 state view, core의 독립 실행 유지.

## 2. P0 — 실제 발음하는 typed DSP 엔진 (우선 착수)

### P0-01 IR 및 검증
최소 데이터 계약(필드명 예시, 버전 관리 필수):
- Genome: schema_version, genome_id, dsp_graph, behavior_graph(optional until P2), traits, provenance.
- DspGraph: nodes, edges, input/output mappings, parameter bindings.
- Node: stable node_id, operator_id/version, typed parameters.
- Edge: source node/port, destination node/port, signal kind, unit.
- Signal kinds: audio f32, control f32, event; mono/stereo 및 rate를 명시. 암묵적 Hz↔semitone, dB↔linear 변환 금지.
- OperatorDescriptor: port types/units, parameter range/default, state size, latency, resource estimate, implementation version.
- Snapshot: genome hash, macros, seed, engine/schema version; P2에서 ecology 및 event log 확장.

유효성: 중복 ID, 존재하지 않는 노드/포트, 타입/단위/채널 불일치, 비유한 수치, 범위 위반, 과도한 노드/메모리, 출력 누락을 구체적 에러로 거부. zero-delay cycle은 거부. P0은 acyclic graph부터 구현; P2 이전 명시적 지연 feedback을 별도 시험 후 도입. canonical serialization/hash는 키·순서 규칙을 명시하며 content hash 계산에서 자기 참조 필드 제외.

### P0-02 발음 엔진
최소 연산자: MIDI pitch/velocity/gate, sine, triangle 또는 band-limited oscillator, deterministic noise, ADSR, gain, mixer, multiply/ring mod, PM/FM 또는 동등한 phase/frequency modulation, 안정 범위의 low-pass, stereo output. 구체적 구현/범위/aliasing 제한은 문서화. P0에서는 노드 기반 모듈레이션을 실제로 실행한다.

- Note On/Off, velocity, note frequency, ADSR release, 8 voice pool(초기 목표), deterministic voice stealing, all notes off.
- 동일 genome을 쓰는 voice 사이 oscillator/filter/envelope memory 공유 금지.
- 처리 루프는 sample-offset 이벤트 구간으로 나누거나 동등한 샘플 정확도 확보. 블록 크기 변경에 따라 이벤트 시점이 달라지지 않게 한다.
- preallocate된 scratch/state; 처리 중 blocking lock, allocation/deallocation, I/O 금지.
- 출력에 finite check 및 bounded gain/guard 적용. guard 작동은 카운트로 기록하며 항상 clipping되는 patch를 정상으로 판정하지 않는다.
- sample rate 44.1/48/96 kHz 및 64/128/512/1024 frame blocks 초기 매트릭스.

### P0-03 실행 도구 및 실제 산출물
CLI의 명령 계약 제안(실제 명령은 README에 일치시켜 기록):
```sh
cargo run -p genesis-cli -- validate fixtures/genomes/fm.json
cargo run -p genesis-cli -- render --genome fixtures/genomes/fm.json --events fixtures/events/chord.json --seed 42 --sample-rate 48000 --out artifacts/fm.wav
cargo run -p genesis-cli -- render --genome fixtures/genomes/ring.json --events fixtures/events/chord.json --seed 42 --sample-rate 48000 --out artifacts/ring.wav
cargo test --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```
실제 graph 구조가 다른 2종 이상을 동일 MIDI 입력으로 렌더. 예: FM/PM voice와 ring-mod/filter voice. JSON event fixture는 sample index, note, velocity, event type을 명시. SMF import는 P0 필수 아님; 이벤트 입력과 실제 MIDI note 의미를 검증. WAV는 stereo PCM 또는 float 형식과 gain을 명시하고 보고서에 경로/해시/샘플레이트/길이/peak/RMS 기록. 소리가 없는 placeholder WAV 금지.

### P0 수용 조건
| ID | 완료 기준 |
|---|---|
| AC-P0-01 | 두 genome 유효·실행 가능; 잘못된 port/NaN/cycle/size를 typed error로 거부 |
| AC-P0-02 | sine 440 Hz 기본 패치의 실측 주파수 허용오차 1 Hz 이내(충분한 분석 구간); MIDI 음정과 release 검증 |
| AC-P0-03 | 두 그래프가 비무음·유한 출력이며 level-match 후 서로 다른 구조/스펙트럼; WAV 두 개 제공 |
| AC-P0-04 | 동일 엔진/seed/events/설정에서 repeat render 동일; block partition 변경 시 허용오차를 정의하고 비교 |
| AC-P0-05 | polyphony, note off, voice stealing, all notes off 및 state 독립성 시험 |
| AC-P0-06 | 표준 lint/test, 처리 중 할당 계측 또는 명시적 검증; 성능 수치와 한계 보고 |
| AC-P0-07 | 명령 한 번으로 재현 가능한 산출물 및 증거; 직접 청취는 별도 기록, 불가능하면 NOT RUN |

## 3. P1 — Windows x64 VST3 instrument

SDK/래퍼 ADR: 공식 VST3 SDK + thin C ABI adapter와 Rust wrapper 후보를 비교한다. 정확한 버전, 라이선스/배포 의무, 유지보수, host threading, validator 및 editor 지원을 공식 출처에서 확인. 제품 라이선스 결정을 선행하지 말고 호환이 불명확한 dependency는 승인 전 도입하지 않는다. 필요한 신규 설치/권한이 막히면 명시한다.

- 안정적인 plugin class ID / parameter ID / state version. 처음 배포한 ID 변경 금지.
- stereo output, note event input; audio-in effect/sidechain은 후속 확장. Ableton 프로젝트에서 별도 Renat 프로세스나 인터넷 없이 동작.
- MIDI, sample-offset automation, prepare/reset, sample-rate/block-size change, transport, offline rendering, state restore. 호스트별 실제 전달 지원 차이를 기록.
- host automation은 안정된 Macro 1–8, output level, 승인된 고정 컨트롤에 매핑. 동적 노드마다 host parameter ID를 생성하지 않는다.
- UI 최소: 실제 graph 선택/표시, macro, master, note/voice 상태, snapshot; 후속 ecology UI와 동일 상태 계층. editor 닫아도 DSP 유지.
- 저장된 state는 글로벌 library가 없어도 재생 가능. plugin state 직렬화 시 audio thread에서 I/O/compile을 하지 않는다.
- Windows 빌드 명령, .vst3 artifact, 설치/제거 지침, 의존 라이선스 기록. 일반 사용자 설치는 별도 승인 규칙 유지.

AC-P1: 공식 validator 결과 및 버전, Windows artifact 해시, Ableton 실제 scan/load/연주/automation/save/reopen/freeze or offline bounce/복수 instance/editor reopen. 실제 Ableton 사용 불가 시 해당 항목 BLOCKED 또는 NOT RUN, validator 대체 금지. 초기 기준: 48 kHz/128 block/8 voices 30분 deadline miss 0 목표, callback p99/p99.9/max 및 테스트 기기 명시. 목표 미달이면 원인/재현 기록.

## 4. P2 — 인공생명과 구조 진화

데이터 계약: immutable Genome, Organism {id, genome_ref, energy, age, behavior_state, adjacency}, Ecosystem {tick, resource_budget, seed, population, environment, rule_version}, VoiceState 별도. 가상 에너지와 실제 출력 진폭 분리. 초기 tick 20 Hz는 sample clock에서 누적 오차 없이 예약. UI 프레임이나 worker wall time이 결정론적 시뮬레이션의 시간을 결정하지 않는다.

- 출생, 감지, 에너지 갱신, 상호 신호/자원, 번식, 은퇴, lineage. 공생이 실제 DSP modulation/routing으로 이어져야 한다.
- mutation operators: parameter, node insert/delete/replace, rewire, behavior change. 최소 두 종류 구조 연산자를 실제로 구현.
- crossover: 타입/단위가 호환되는 서브그래프 교환, 새로운 ID와 부모 관계 기록. invalid 후보 폐기 이유 보존.
- lock semantics: 사용자 잠근 node/edge/parameter를 삭제·변형·우회하는 후보 거부. 보호 대상의 의존 경로까지 계약으로 명시.
- candidate pipeline: propose→validate→compile→offline render→hard gates→gallery→manual/authorized auto adoption.
- runtime graph swap: non-RT prepare, bounded queue, block boundary 또는 예약 sample, crossfade, old plan/state non-RT reclaim. 기존 voice release 또는 state migration 정책 명시. 교체 시 CPU reserve 검사; 실패 시 기존 그래프 유지.
- finite, amplitude, silence, cost, feedback, tail/latency hard gates. host latency 고정/알림 정책 검증 전 latency 변화 후보 자동 채택 금지.

AC-P2: 최소 두 종의 발음·공생 변화·출생/은퇴; 실제 구조 변이 및 교배 후 오디오 비교; 잠금·계보·rollback 검증; fixed seed replay; 1000회 이상 mutation/crossover property test 초기 목표 및 rejected reason 분포. 악성 feedback/queue overflow/worker overload에서도 재생 유지 또는 안전한 복구. 실제 생태계 변화가 UI 및 음향과 일치.

## 5. P3 — 자율적 음향 발견 (Quality-Diversity)

동일 MIDI battery로 후보 렌더: 단음/코드/짧은 반복/velocity 차이. descriptors 초기 2D 예시: normalized spectral centroid + flatness; 공격/시간 변화 등 별도 archive는 확장. silence, NaN/Inf, 과도한 peak, 렌더 실패, 비용 초과를 hard reject. loudness/level-match 기반 비교, 음량만 증가하는 후보의 보상 차단.

MAP-Elites: 명시적 bin edges, per-bin quality 정의, candidate ID 및 feature version. 같은 평가 예산에서 uniform/random/fixed mutation baseline과 비교. 후보별 render metrics, structural diff, parent, reason, cost 기록. descriptor는 미적 가치의 대리 지표일 뿐.
UI: candidate A/B 청취, 실제 graph diff, adopt/reject, branch/undo, archive 탐색; 현 프로젝트 자동 변경 금지(사용자가 승인한 자율 모드 제외).

AC-P3: fixed seeds, 같은 candidate render budget 및 측정된 CPU 비용 보고; coverage, novelty proxy, valid rate, cost 비교. archive save/load, 후보 복원 및 원본 보존. 비교 결과가 불리하면 그대로 보고한다.

## 6. P4 — 자기개선 엔진

초기 구현은 LLM 없이 adaptive operator selection으로 실제 학습을 구현한다. 후보 정책: epsilon-greedy 또는 UCB/contextual bandit. context는 archive region, parent graph class/cost, 최근 실패/성공 통계. action은 mutation/crossover operators. reward는 새로운 유효 bin/개선/실패/비용을 분리 기록. 안전성은 reward와 무관한 하드 게이트. 인간의 명시적 feedback은 개인화 경로에만 사용.

두 policy/archives 분리: discovery(취향 독립, exploration floor)와 preference(명시적 선택 기반). 정책 버전 저장, 전후 비교, rollback 및 초기화. 글로벌 기억 변경이 저장된 project state에 소급되지 않게 한다. 기본 외부 전송 없음.

벤치마크 사전 등록: 동일 candidate budget, 동일 render 설정 및 여러 seed(초기 10개), 학습 seed와 평가 seed 분리; fixed/uniform baseline. coverage/validity/novelty/cost/failure와 seed별 분포를 보고. 초기 연구 판정 예시: held-out coverage median이 baseline보다 높고 실패율/비용에 사전 정의된 허용 한도 이상 악화 없음. 정확한 임계값은 구현 전에 acceptance 문서에 고정하며 결과에 맞춰 바꾸지 않는다. 개선이 없으면 P4 기능 구현과 자기개선 효과를 별도로 FAIL/미입증 표시. 학습 자체가 작동하는지 정책 선택 확률 변화 및 업데이트 로그로 확인.
AC-P4: 두 독립 경로, 학습 전후 통계, 롤백, memory 삭제/내보내기, project isolation, 동일 저장본 재현. 장기적으로 더 좋은 소리를 보장한다고 주장하지 않는다.

## 7. P5 — Renat Table 호환

본체 repo는 별도 승인/브랜치: ronarkim-max/creative-workstation. 작업 시 본체 AGENTS 및 최신 원문, 실제 IR/engine/plugin host 계약 확인. 선행 작업의 merge 여부/버전 확인. 이 명세만으로 host 존재를 가정하지 않는다.

- Route A: 동일 .vst3를 표준 host에서 로드; MIDI, audio, macros, state, latency.
- Route B: .genesis의 실제 graph/behavior/lineage/environment/asset manifest를 native adapter로 import/export. 안정적 operator IDs와 의미/단위/타입 mapping table 작성. 미지원 연산자를 대체한 경우 exact round-trip으로 표시 금지.
- 공유 코어 또는 버전된 portable IR, 호스트 SDK와 독립된 fixture 계약 우선. 외부 신호를 environment ports로 연결. 일반 DAW에서는 내부 simulation/macro로 동일 인터페이스 지원.
- Renat에서 node/parameter/edge 수정 후 다시 GENESIS에서 실행해야 한다. 결과 WAV나 screenshot만 교환하는 것은 실패.

AC-P5: 동일 genome/state를 양쪽에서 실행, graph canonical equality 또는 명시적 변환, 수치/청취 비교, 실제 구조 수정 후 역방향 import, state 복원, 불일치 보고. 본체 Host가 없으면 Route A는 BLOCKED이며 mock을 실제 호환으로 주장하지 않는다.

## 8. P6 — 개방형 진화 연구

행동/생태 규칙 교배 및 진화, operator DSL/graph template 제안, 격리 검증, 후보 registry 및 종 공유 확장. 우선 typed bounded DSL; 임의 native code 실행 금지. untrusted 후보를 별도 제한 프로세스에서 시간/메모리/파일/네트워크 권한을 제약해 검증. 운영체제 수준 격리가 없으면 외부 코드 실행 기능은 비활성. 실행 가능한 산출물 registry 승격은 검증·승인·버전·라이선스 기록 후. 기존 프로젝트의 operator version 보존.

## 9. 공통 상태·복구·보안·UI

Project state에는 canonical graph, macro mapping, seed/RNG, ecology snapshot, recorded event log, engine/schema/operator versions, asset hashes를 포함. Global memory와 분리. 초기 restore는 동일 설정의 재생 시작점 재현, 임의 sample에서 oscillator/filter memory까지 완전 재개는 별도 지원 및 시험. seek/loop/offline bounce에서 worker scheduling에 의존하지 않는 frozen/replay 정책. Freeze는 진화/생태 변경을 고정하되 MIDI/ADSR 진행은 유지. migration failure는 원본 보존 및 구체적 오류.

.genesis package는 versioned manifest + immutable species/lineage/state + 권한 있는 content-addressed assets. 크기/경로/압축률/asset count/graph bound 검사, path traversal/zip bomb/unsupported operator 거부. 외부 package import 시 코드 실행 금지. 프로젝트 원본 overwrite 금지, branch/undo/rollback.

UI는 실제 core 상태를 표시. PLAY/EVOLVE/LAB는 기능을 나누되 공통 상태. Population/Mutation/Symbiosis/Selection/Autonomy/Memory/Freeze/Macros, organism solo/inspect, graph editor, lineage, gallery, species library. 외관 최종안 미확정. 기본 악기 연주와 고급 구조 편집 양립; UI mock은 구현 증거가 아니다.

## 10. 개발 운영 및 증거

- P0 IR/runtime API를 먼저 고정. 이후 fixture/test, CLI, GUI, ecology, plugin build 등 독립 경계를 병렬화할 수 있다. shared files 담당자 지정; 충돌하는 브랜치 동시 수정 금지.
- 매 단계마다 해당 제품 정본 절과 수용 조건 읽기. 새 의존성 버전 및 라이선스 ADR, lockfile, CI/실제 기기 결과 기록. 비용/권한/설치 승인 정책 유지.
- docs/acceptance/STATUS.md에 ID별 PASS/FAIL/BLOCKED/NOT RUN, commit, 환경, command, artifact/log path, 한계, 다음 조치 기록. 기능 완료율은 이 기준으로만 산정.
- CI는 가능한 실제 테스트를 실행하고 smoke WAV와 검증 로그를 artifact로 저장. 거짓 PASS, skip 은폐, test 약화 금지. 유효한 환경에서만 host evidence 기록.
- 성능은 release build, hardware, sample rate/block size/voice count, duration, p99/p99.9/max 및 miss, worker enabled 여부를 분리 보고. 48kHz/128 samples deadline 약 2.67ms는 block budget이지 전체 입출력 지연 수치가 아니다.
- 사용자 귀로 듣기, Windows Ableton 설치/검증, Renat 양쪽 실행을 독립 수용 항목으로 둔다.
- 안전한 개발 단계에서 실패하면 원인 분석→수정→재시험 반복(동일 AC 최대 3회 자동 수정 후 원인/대안 보고). 막힌 항목만 분리하고 나머지 독립 작업 진행. 비용/실행 예산을 무한으로 두지 않는다.
- 첫 보고: 브랜치/commit, 읽은 문서, 변경 파일, AC-P0별 판정, WAV 산출물, 재현 명령, 실제 수행한 시험, 남은 위험과 승인 필요 사항. Draft PR에 연결. main 병합·기존 본체 변경 금지.

## 11. 제품 전체의 완료 기준

P0는 초기 엔진, P1은 설치 가능한 악기, P2는 실제 인공생명, P3은 자율 발견, P4는 검증 가능한 자기개선, P5는 실질 호환, P6은 개방형 연구다. MVP와 전체 제품, 정식 배포를 구분한다. GENESIS의 핵심을 단순 preset randomizer로 축소하지 않는다. 반대로 무제한 진화, 의식, 세계 최초, 음악적 우월성은 근거 없이 주장하지 않는다.
