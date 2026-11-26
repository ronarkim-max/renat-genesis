# RENAT : GENESIS — 제품 비전 및 기술 설계

> 2026-11-27 KST 방향 수정. 연주 화면은 일반 VST 신스의 조작 방식을 따른다. 최신 [Issue #3](https://github.com/ronarkim-max/renat-genesis/issues/3) 및 [W0–W3 아키텍처 결정](ADR/0004-synthesis-ecosystems.md)을 이 문서와 함께 적용한다. 아래 v0.1은 원래 수용 기준과 이력을 보존한다.

- 문서 버전: 0.1 / 2026-11-27
- 상태: 개념 설계 및 개발 제안. 구현·빌드·청취 검증 전.
- 사용자 확정 방향: 인공생명과 자기개선을 결합한 VST 플러그인. Ableton Live에서 일반 음악 제작에 독립적으로 사용 가능하며 Renat Table에서도 호환되어야 한다.
- 설계자 제안: GENESIS라는 이름, 신디사이저 우선 개발, 아래 수치·기술·로드맵은 초기 제안이며 확정 사양이 아니다. Renat Table 전체 구조 변경은 별도 작업으로 취급한다.

## 1. 제품의 존재 이유

GENESIS는 생명체를 시각화하는 기존 신디사이저가 아니다. 생명체의 유전자 자체가 실행 가능한 합성·신호처리 그래프이고, 생명체의 상호작용이 새로운 소리를 구성하는 악기다. 사용자가 음악을 만들면서 특정 생명체를 보존하고 환경을 바꾸면, 생태계는 새로운 구조를 발견한다. 장기적으로는 어떤 방식으로 구조를 탐색할지 결정하는 시스템도 경험에 따라 개선한다.

핵심 명제: **프리셋을 공유하는 악기가 아니라 종을 공유하는 악기.**

- 일반 DAW: MIDI 입력만으로 즉시 연주. 별도 프로그램, 계정, 외부 AI 서비스 필요 없음.
- Renat Table: 동일한 DSP를 실행하고 구조·상태·계보를 실제 노드로 열어 분석·수정·재조합한다.
- 예술적 가치: 인간이 직접 알고리즘을 설계하는 작업과 자율적인 음향 발견을 동등하게 지원한다. 창작자의 선택이 항상 최종 결정권을 갖는다.
- 비목표: 생물학적 생명 구현, 의식, 무제한 자가 코드 수정, 취향 예측을 통한 단일 최적 음색 수렴, Ableton과 Renat의 실시간 연결 자체.

## 2. 창작 경험

### 2.1 세 가지 작업 방식

| 모드 | 행동 | 결과 |
|---|---|---|
| PLAY | 현재 생태계를 고정 또는 제한적으로 변화시키며 MIDI 연주 | 제어 가능한 신디사이저 |
| EVOLVE | 생태계가 변이·교배·선택하며 후보를 생성. 채택 여부를 사람이 선택하거나 사전 설정한 자율 규칙으로 결정 | 예측하지 못한 음색 및 구조 |
| LAB | 그래프·유전자·생태 규칙을 직접 수정하고 후보를 A/B 청취 | 정밀한 알고리즘 설계와 실험 |

이 세 모드는 화면 세 개를 강제하지 않는다. 동일한 상태를 다른 수준으로 제어한다. Freeze는 진화·생태 규칙을 구분해 고정할 수 있고 오실레이터나 엔벌로프 같은 연주용 상태의 정상 동작을 멈추는 기능이 아니다.

### 2.2 사용 사례

- MIDI 코드 입력 → 군집 내 FM·웨이브가이드 생명체가 서로를 변조 → 화성에 반응하는 유기적 패드. NOTE ON/OFF와 음정은 사용자 의도를 따른다.
- 퍼커션 프리셋 대신 짧은 감쇠를 갖는 개체 선택 → 세대를 거쳐 충격음과 공진이 교배 → 리듬의 텍스처를 변화시킨다.
- 드론 생태계에서 생명체 하나를 격리 → 해당 유전자의 신호 경로를 직접 수정 → 다른 생태계에 이식한다.
- 사용자가 선호하지 않는 후보도 탐색용 계보로 보존 → 몇 달 뒤 다른 작품에서 재발견한다.
- Renat에서 3D 오브젝트 속도나 물리 시뮬레이션 변수를 노출된 환경 포트로 연결 → 소리가 환경에 반응. 표준 DAW에서는 해당 포트를 매크로나 자체 시뮬레이션으로 대체한다.

## 3. 인공생명 모델

### 3.1 유전자와 개체를 분리한다

Genome은 상속되는 불변 명세. Organism은 Genome을 실행하는 개별 상태. Voice는 MIDI 음을 처리하는 실시간 DSP 상태. 여러 개체/보이스가 같은 Genome을 참조해도 위상·필터 메모리 등은 공유하지 않는다.

유전자 구성:

- `dsp_graph`: typed nodes, edges, units, signal rates, parameter values, modulation ranges.
- `behavior_graph`: 환경 감지, 에너지 변화, 신호 송신·수신, 번식 및 반응 규칙.
- `traits`: 생존 비용, 감지 대역, 연결 선호, 변이 가능 영역, 보호/잠금 설정.
- `metadata`: ID, 부모 ID, 세대, 변이 기록, schema/engine version, seed, content hash.
- `resources`: 필수 테이블·샘플 등 해시로 참조되는 자산. 공유할 권한이 있는 자산만 포함.

초기 DSP 연산자 후보: sine/triangle/band-limited oscillator, noise, ADSR, gain, mixer, filter, soft clip, ring modulation, FM/PM, delay, resonator. 이후 wavetable, granular, waveguide, spectral processing. 단위와 범위는 노드마다 정의한다. 예: Hz, semitone, linear gain, dB, seconds; 오디오와 제어 포트 구분. 피드백은 명시적인 지연 노드를 거쳐야 한다.

### 3.2 생태계의 상태와 관계

개체 i의 에너지 E, 나이 A, 위치 X(시각화/선택적 공간 모델), 내부 행동 상태 B, 유전자 G를 둔다. 가상 에너지는 음향 진폭과 별개의 수치다. 초기 제안:

`E_i(t+Δt) = clamp(E_i(t) + Δt * (R_i + S_i - C_i - D_i), 0, E_max)`

- R: 환경의 공급(예: MIDI 활동이나 사용자 환경 노브).
- S: 공생·상호 신호 전달에 대한 보상. 경쟁과 공생 가중치는 환경 조건에 따라 달라진다.
- C: 노드 수, 연결 수, 활성 보이스 등 계산 비용의 추정치.
- D: 생태계 유지비. 실제 CPU 시간은 안전 예산에만 쓰고 결정론적 시뮬레이션 적합도에 직접 사용하지 않는다.

`out_i[n] = DSP(G_i, voice_state_i, midi[n], env_i, received_signals_i[n])`

개체 출력의 조합은 항상 gain budget을 적용한다. 에너지량이 크다고 곧바로 큰 소리가 나거나 살아남는 구조가 되지 않도록 한다. 개체 간 오디오 연결은 명시적 지연 및 안정성 제한을 사용하며 제어 연결은 smoothing과 범위 제한을 적용한다.

### 3.3 생애주기

1. 초기 종 생성 → MIDI·환경·이웃 신호를 받아 발음.
2. 제어 tick마다 행동 규칙 및 에너지 갱신.
3. 번식 조건을 만족하면 부모 Genome에서 후보를 만든다.
4. 후보를 별도 작업 스레드에서 컴파일하고 오프라인 렌더·검증.
5. 안전한 후보만 갤러리에 등록. 수동/자율 채택 규칙에 따라 새 개체로 삽입한다.
6. 비용·생존 조건에 따라 은퇴. 사용자가 잠근 종은 보존하며 기존 계보는 삭제되지 않는다.

오디오와 생태 시뮬레이션의 시간을 구분한다. 초기 목표: 오디오 44.1/48/96 kHz, 생태 tick 20 Hz(가변 가능), UI 30~60 Hz. 진화 속도는 후보 렌더 비용에 따라 달라진다. Offline bounce에서 벽시계 기반 후보 완료 순서가 결과를 바꾸지 않게 고정 또는 기록된 이벤트 재생 모드를 둔다.

### 3.4 유전자 변이·교배

- 파라미터 변이: 유전자가 선언한 유효 범위 내 변경.
- 노드 삽입/삭제/교체: 동일 신호 타입과 단위를 유지하거나 명시적 변환을 삽입.
- 신호 경로 변이: source/destination 변경, 병렬·직렬 조합, 모듈레이션 관계 변경.
- 행동 변이: 생존·감지·번식·자원 할당 규칙 변경.
- 교배: 호환되는 인터페이스를 가진 부분 그래프를 교환. 부모의 노드 ID/역사적 표지를 활용하며 포트 검증 후 새 ID 부여.
- 사용자 잠금: 노드/서브그래프/파라미터/음정 관계 등 특정 요소는 변이 대상에서 제외.

변이 결과가 새로운 기능이나 더 나은 음색을 항상 보장하지 않는다. 컴파일 성공과 음악적 유효성은 별도 지표다.

## 4. 자기개선 시스템: 진화의 진화

### 4.1 1층 — Genome 탐색

Genetic Programming + Quality-Diversity(QD). 초기에는 생성·변이·교배를 타입 안전한 그래프 수준에서만 수행한다. MAP-Elites 계열 아카이브를 사용하여 하나의 최고 점수로 모든 후보를 수렴시키지 않고 서로 다른 음향 영역의 유효 후보를 보존한다.

음향 기술자 후보: spectral centroid, spectral flatness, onset density, temporal modulation spectrum, attack/decay, pitch stability, harmonicity, stereo correlation. 여러 MIDI 패턴·음정·벨로시티로 렌더링한 특성을 함께 측정. 장르·소리의 가치 판단으로 오해하지 않는다. 특징 공간의 근접은 지각 유사성을 완전히 설명하지 못한다.

초기에는 정해진 저차원 descriptor 2~3개와 여러 아카이브를 사용한다. 빈 bin 채우기, 기존 bin 내 사용자 정의 목표 개선, 별도 novelty archive 보존을 함께 지원한다.

### 4.2 2층 — 생태 규칙 탐색

환경의 자원 공급, 개체의 상호작용, 생애주기, 공생 연결 규칙도 후보 유전자로 다룬다. 생태계 수준의 평가에서는 개체 수 유지, 구조 다양성, 동적 변화 범위, 제어 가능성 및 계산 비용을 관찰한다. 무음이나 포화로 보상값만 높이는 실패 사례를 차단한다. 사용자에게 생태계 전체의 snapshot/branch와 두 생태계 간 이식을 허용한다.

### 4.3 3층 — 탐색 전략의 자기개선 (제품 차별화의 핵심 가설)

고정된 변이 확률을 계속 반복하는 대신 adaptive operator selection으로 변이 방식 자체를 학습한다. 예: 문맥에 따른 bandit이 `add_node`, `swap_subgraph`, `rewire`, `change_behavior`, `adjust_parameter`의 선택 확률을 갱신한다.

후보별 기록: 부모 구조·현재 descriptor 영역·선택한 연산·실패 이유·새 bin 점유·구조 차이·사용자 채택·렌더 비용. `reward = w_n*novelty + w_q*archive_improvement + w_u*explicit_feedback - w_c*cost - w_f*failure`는 초기 연구용 형식이며, 가중치와 objective를 나중에 검증한다. 탐색 모드에서는 사용자 취향 항을 제외한다. 안전성은 가중치로 상쇄할 수 없는 하드 게이트다.

- 취향 경로: 명시적으로 선택·보존·평가한 후보 기반으로 개인화. 단순히 오래 듣거나 많이 썼다고 긍정 평가로 단정하지 않는다.
- 발견 경로: 개인 취향 점수와 독립된 탐색. 최소 탐색 확률과 독립 archive로 다양성을 보존.
- 학습 전략 자체의 버전 관리: policy 업데이트 전후 고정 seed/동일 렌더 예산으로 비교. 향상이 없으면 롤백.
- 장기 연구: local model이 typed operator DSL이나 새 그래프 템플릿을 제안하고 sandbox에서 검증. 통과한 연산자만 후보 registry에 추가. AI의 자유 코드가 오디오 콜백 또는 DAW 프로세스에서 직접 실행되지 않는다. 외부 AI API는 기본값이 아니며 별도 동의 및 비용 정책 필요.

**정의:** 단순 세대 증가 또는 무작위 파라미터 변경을 자기개선으로 부르지 않는다. 동일 탐색 예산에서 새 음향 영역/유효 후보 수를 늘리는지, 비용 및 실패율이 악화되지 않는지를 비교해야 한다. 정량 지표 개선이 예술적 우월성을 보장하지 않는다.

## 5. DSP 및 실시간 아키텍처

```text
VST3 host / Renat native host
  | MIDI + automation + transport / audio buses
  v
host adapter --> preallocated voice pool --> active compiled DSP graph --> output guard
                         ^                               |
                         | atomic snapshot swap          | bounded telemetry
                  prepared graph queue                    v
                         ^                        control/ecology thread
                         |                               |
             validate / offline render <--------- evolution worker
                         |                               |
                         +--> archive / lineage / policy (non-RT)
```

- Rust `genesis-core`는 오디오 호스트와 독립. DSP graph IR, deterministic simulation, snapshot, renderer, evaluator가 공통.
- VST3 wrapper는 MIDI note events, sample-offset automation, sample rate/block size, state restore를 처리. Renat adapter는 동일 코어 또는 버전이 맞는 VST3를 사용한다.
- 오디오 콜백: 동적 할당·해제, mutex 대기, 파일/네트워크 I/O, 그래프 컴파일, AI 추론, 동기 IPC 금지. 작업 큐는 bounded/nonblocking, overflow 정책 명시. 참조 해제 등 destructor 비용도 non-RT로 이동.
- 새 그래프는 별도 스레드에서 buffer와 state를 준비. 블록 경계 또는 예약된 sample index에서 교체하며 짧은 crossfade. 활성 MIDI note 상태와 voice allocation을 교체 규칙에 따라 이관하거나 기존 voice를 종료까지 유지한다.
- 고정 최대 지연 또는 호스트 latency notification 정책 사용. 그래프 진화로 예고 없이 latency가 바뀌어 트랙 정렬을 깨뜨리지 않는다. 과도한 tail의 처리 규칙도 명시한다.
- 안정성: 타입·포트 검증, 비정상 수치(NaN/Inf) 및 denormal 처리, 명시적 피드백 지연, 연산별 범위/안정 영역, peak guard와 gain staging. 복잡한 피드백 안정성을 완전 증명했다고 주장하지 않는다.
- 교체 시 두 그래프 동시 실행 비용까지 계산. 예산 초과 후보는 보류. 실시간 여유가 없으면 진화 워커 일시 정지. watchdog과 rollback을 둔다.

초기 개발 목표(벤치마크 전 가설): 8~16개체, 8개 MIDI voice, 개체당 최대 32노드, worker 1개, 64~1024 samples host block 대응. 환경마다 CPU가 다르므로 고정 비율 보장을 하지 않는다. 지정 Windows 기준기기에서 48 kHz/128 samples/8 voices, 30분 연주 시 deadline miss 0을 MVP 목표로 한다. 실제 오디오 콜백 worst-case/p99/p99.9와 dropout을 기록한다. 초기 수치는 구현 검증을 통해 조정하되 장기 창작 가능성의 절대 한도로 고정하지 않는다.

## 6. 사용자 인터페이스

기본 UI: 간결한 어두운 배경과 실제 데이터 기반의 생태계 뷰. 장식용 생명체 그림을 생성 상태로 속이지 않는다.

| 컨트롤 | 의미 |
|---|---|
| Population | 개체 목표 수/자원 예산. 실제 개체 수는 별도 표시 |
| Mutation | 유전자 변이 발생 빈도와 강도. 구조/파라미터 세부 분리 |
| Symbiosis | 상호신호 교환의 연결 확률/가중치 |
| Selection | 환경의 생존·후보 선택 압력. 취향/다양성 경로 구분 |
| Autonomy | 후보 자동 채택 권한. 수동/제안/자율 전환 |
| Memory | 계보·개인화 기록/복원 정책. 삭제와 내보내기 제어 |
| Freeze | 현재 구조 및 선택한 생태 상태 고정 |
| Macro 1–8 | 사용자 지정 매핑, DAW automation 가능 |

클릭: 개체 청취/solo/inspect. 그래프 열기: 실제 실행 노드, 포트, 연결과 유전자 변화 diff. Gallery: 변이 전후 A/B, 후보 채택, 폐기, 분기, 되돌리기. Lineage: 부모·자식·세대 관계. Species library: 저장, 태그, 이식. 최초 설치에서는 MIDI만 입력하면 소리가 나야 한다. 고급 조작을 하기 위해 별도 외부 앱을 강제하지 않는다.

## 7. 상태·재현성·종 공유

두 종류의 데이터를 분리한다.

- Project state: 현재 유전자/생태계/파라미터/그래프, RNG 상태, seed, 선택한 freeze/recorded evolution 모드, 엔진 버전, 콘텐츠 참조. DAW 프로젝트에 자체 포함하거나 휴대 가능한 패키지로 저장하여 글로벌 기억이 없어도 복원.
- Global library: 사용자 장기 종 저장소, 명시적 피드백, 탐색 policy 통계. 프로젝트 간 공유는 opt-in. 기존 프로젝트의 소리를 조용히 바꾸지 않는다.

결정론적 모드에서는 절대 sample index, transport/tempo 입력, seed 및 채택 이벤트 로그로 재생. 저장 시점의 지속 DSP 메모리까지 동일하게 재개해야 하는 모드는 별도 snapshot 정책 사용. DAW 프로젝트 재생 시작 시 동일 음색 복원과 임의 지점 DSP 상태의 완전 동일 재개를 구분한다. 동일 엔진/환경 내 재현을 우선 검증하며 플랫폼 간 bit-identical을 선약하지 않는다.

제안 교환 규격 `.genesis`(zip container 또는 단일 manifest+assets, 버전 확정 전):

```text
manifest.json         # schema_version, engine version, hashes, required operators
species/*.json       # canonical typed graphs + behavior + metadata
lineage.json         # parent ids + mutation history
state.json           # environmental and RNG snapshot (optional)
assets/              # authorized content-addressed tables/samples (optional)
```

외부 파일은 크기/경로/노드 수/자원 검증, 해시 및 지원 operator 검사. zip slip, 압축 폭탄, 실행 코드 자동 실행 금지. 신뢰하지 않은 종은 별도 sandbox로 렌더. 모르는 operator는 누락으로 보고하며 음색이 다르면 동일 재현으로 표시하지 않는다.

## 8. VST3 및 Renat Table 호환

### 8.1 일반 DAW

동일 설치본을 Ableton Live에서 스캔, MIDI track에 로드, 노트 입력, automation, preset/project state 저장 및 복원, offline render 가능하게 한다. Renat, 인터넷, 외부 AI 모델 없이 기본 생성/진화 가능. Windows x64 우선. macOS 등은 이후 별도 빌드/서명/호스트 검증. 첫 제품은 VST3 instrument로 하고 audio-input effect 및 sidechain은 후속 확장으로 검토한다.

VST3 parameter ID와 plugin class ID는 안정적으로 고정. 동적으로 변하는 노드마다 host parameter를 추가하는 대신 안정된 매크로 ID를 사용하고 내부 매핑을 저장한다. 샘플 오프셋 자동화를 지원하되 실제 DAW가 제공하는 이벤트 및 타이밍을 검증한다.

### 8.2 Renat Table

두 경로를 함께 목표로 한다.

1. 표준 VST3 Host로 로드: 외부 노드에 노출된 MIDI/오디오/매크로 포트 연결. Renat의 Host 구현이 완료돼야 한다.
2. native graph import 또는 shared core adapter: `.genesis` Genome·행동·상태·계보를 손실 없이 가져오고, 실제 노드를 Renat 편집기에서 수정 후 다시 export. 양쪽 IR의 의미가 다르면 변환 경계를 명시하고 round-trip을 검증한다. 단순한 오디오 결과나 그래프 그림만 가져오는 것으로 완료 처리하지 않는다.

기존 `ronarkim-max/creative-workstation`은 별도 제품 저장소. 통합 시점에 `AGENTS.md`, 최신 철학·결정·IR/엔진 계약과 작업 브랜치를 확인한다. 이번 문서는 기존 제품 코드 변경이나 Host 구현 완료를 의미하지 않는다. 제3자 폐쇄형 VST의 내부 코드를 추출하는 기능도 목표가 아니다.

## 9. 기술 스택 및 라이선스

- 제안: Rust core + Steinberg 공식 VST3 SDK의 얇은 C++/C ABI 어댑터를 비교 기준으로 삼는다. 2026-11-27 확인한 공식 SDK는 MIT 라이선스. SDK 및 binding의 정확한 버전·라이선스는 lockfile로 고정한다. VST 명칭·로고 규칙은 별도 준수.
- Rust plugin framework는 선택 후보일 뿐이다. NIH-plug의 문서에는 기존 VST3 binding으로 빌드한 플러그인이 GPLv3 준수가 필요하다고 명시되어 있으므로, 상용/폐쇄 소스 여부를 결정하기 전 채택하지 않는다. 다른 Rust framework 역시 의존성·유지보수·validator 통과 여부를 검토한다.
- UI는 host-embedded editor가 검증된 라이브러리 선택. WebView나 별도 프로세스를 기본값으로 강제하지 않는다.
- 데이터: versioned JSON + canonical hash + binary cache. schema migration 및 이전 파일 열기 시험 필요.
- 기본 AI: CPU에서 돌아가는 통계적 adaptive operator selection. 딥러닝·LLM·GPU 의존은 장기 선택 기능.
- 향후 외부 알고리즘/라이브러리/샘플 도입 시 라이선스 목록, 출처, 고정 버전, 배포 의무 기록. 제품 공개 여부와 라이선스 정책은 사용자 결정 사항.

## 10. 독립 저장소 구조 (제안)

```text
renat-genesis/
  README.md
  AGENTS.md
  docs/
    GENESIS_DESIGN_SPEC.md
    ADR/                   # 의사결정과 근거
    acceptance/            # 검증 조건과 증거
  crates/
    genesis-ir/
    genesis-dsp/
    genesis-ecology/
    genesis-evolution/
    genesis-state/
    genesis-renderer/
  plugin/vst3/             # SDK adapter + editor
  integration/renat/       # adapter + exchange fixtures
  fixtures/                # MIDI, reference genomes, golden renders
  tests/                   # property, host, performance, audio
  experiments/             # 격리된 새 연산자·진화 정책 연구
```

초기 개발에서 필요 없는 crate 분리는 하지 않는다. 위 구조는 책임 경계의 방향이며 실제 규모에 맞게 단순화 가능.

## 11. 개발 단계와 수용 기준

| 단계 | 구현 | 완료 증거 |
|---|---|---|
| P0: DSP vertical slice | typed graph, polyphonic voice, MIDI, offline renderer | 서로 다른 두 유전자 실제 렌더; MIDI note/off 정상, 정상 출력 |
| P1: VST3 instrument | wrapper, 기본 UI, state, 매크로 | VST3 validator 통과 및 Windows Ableton 실제 스캔·연주·자동화·저장/재열기·bounce |
| P2: Living synthesis | 생태 모델, 공생, 번식, 유전자 변이/교배 | 구조 변화가 오디오 변화로 이어지는 실측; 계보와 잠금, CPU 측정 |
| P3: Discovery | QD archive, 후보 렌더, A/B 채택 | fixed mutation 대비 동일 예산의 탐색 결과, 원본 복원, 후보 품질 실패 기록 |
| P4: Self-improvement | adaptive operator policy, 독립 취향/탐색 memory | 동일한 예산과 여러 seed에서 학습 전후 비교, 데이터 삭제, project isolation |
| P5: Renat integration | VST host 호환, native import/export | 동일 구조·파라미터·환경 상태 round-trip; 고정 조건에서 수치/청취 비교; 실제 편집 후 재실행 |
| P6: Open-ended research | 생태 규칙 진화, 검증된 새 DSP DSL 연산자, 종 교환 확장 | sandbox·성능·보안·음악적 실험 결과, 이전 버전 호환성 |

P0~P2에서는 빠르게 실제 연주 가능한 수직 경로를 만들되 가짜 시뮬레이션이나 시각화만으로 통과하지 않는다. P3~P5는 API 및 시험 경계가 고정되면 병렬화 가능. Renat Table 작업을 방해하지 않도록 독립 브랜치·저장소 운영. 단계 완료와 제품 정식 출시를 구분한다.

## 12. 필수 검증 매트릭스

- DSP: aliasing/주파수 응답/피드백/NaN/Inf/denormal, 음정 추적, 다중 샘플레이트, voice stealing, mute/solo, 장시간 출력.
- VST3: validator, host plugin scan, sample-offset MIDI 및 automation, state save/load, seek, loop, sample rate/block-size change, bypass, offline rendering, 여러 instance 독립성, plugin UI close/reopen.
- 진화: property/fuzz tests로 잘못된 graph 거부, mutation·crossover 후 유효성, 잠금 준수, ancestry, 사용자 선택 rollback, 장시간 resource bound.
- 자기개선: 동일 렌더/CPU 예산, 최소 10개 seed의 고정 벤치마크(초기 목표), random/uniform/fixed policy baseline. archive coverage, valid candidate ratio, novelty proxy, 사용자 독립 청취, cost, 실패율을 분리 보고. 개선 없으면 자기개선 성공 주장 금지.
- 복원: project state round-trip, library 삭제 후 재열기, 정책 갱신 전 프로젝트 불변, freeze 및 기록된 진화 replay. 호스트에서 실제 저장 후 재실행 검증.
- 안전: 파일/네트워크 접근 차단, 악성 Genome 및 archive, CPU/memory 폭주, 오디오 queue overflow, 그래프 교체 실패, 복구 및 기존 프로젝트 보존.
- Renat: 동일 Genome의 실제 그래프 구조·연결·상태 교환, 외부 parameter mapping, 양쪽 렌더 비교. 호환하지 않는 연산은 정확히 표시.
- 청취: 합성 구조 3종 이상을 작품에 사용할 수 있는 패치로 만들고 직접 연주·A/B 평가. 기술적 테스트 성공과 아티스트 평가를 구별한다.

보고 규칙: PASS / FAIL / BLOCKED / NOT RUN 구분. CI 통과는 실제 Ableton·Renat·청취 검증의 대체가 아니다. 기준기기와 로그, 재현 절차, commit hash를 함께 남긴다.

## 13. 주요 리스크와 의사결정

| 리스크 | 대응 |
|---|---|
| 무작위 노이즈만 늘어남 | QD, 실제 청취, 음정/구조 보호, 목표 및 자유 탐색 독립 |
| 음량만 커지거나 침묵하는 생존 편향 | 에너지와 진폭 분리, 안전성 게이트, 목표 지표 검증 |
| 실시간 CPU 초과 | 제한된 voice/graph pool, non-RT compile, crossfade reserve, worker pause |
| 진화로 프로젝트 음색이 변함 | immutable snapshot, seed/event log, global policy isolation |
| 취향의 에코 챔버 | 독립 novelty archive, 명시적 feedback, exploration floor |
| AI가 위험한 연산자를 생성 | typed DSL, 검증, 별도 sandbox, CPU/memory quota, 사용자 승인 |
| 호환성 및 라이선스 | 공식 SDK 기준, 실제 host 검증, 별도 Renat adapter, 의존성 심사 |

미확정: 제품 이름, 독립 저장소 이름, 배포 라이선스, 최종 UI, instrument/effect 동시 지원 범위, cloud AI 여부, 공개 종 마켓 여부. 초기 수치는 제안. 새로운 창작 제약이나 비용이 생기는 결정은 사용자 승인 후 적용.

## 14. 선행 연구와 기술 자료 (2026-11-27 확인)

1. Jon McCormack, *Eden: an evolutionary sonic ecosystem* (2001). 인공생명체의 음향 신호 송수신과 생존·번식을 결합한 선행 사례. https://research.monash.edu/en/publications/eden-an-evolutionary-sonic-ecosystem/
2. Mouret & Clune, *Illuminating search spaces by mapping elites* (2015). MAP-Elites의 원 논문. https://arxiv.org/abs/1504.04909
3. Pugh, Soros & Stanley, *Quality Diversity: A New Frontier for Evolutionary Computation* (2016). QD 방법론. https://www.frontiersin.org/journals/robotics-and-ai/articles/10.3389/frobt.2016.00040/full
4. *Quality-Diversity Search in Sound Generation: Investigating Innovation Engines for Audio Exploration* (2026, preprint). DSP 그래프 및 CPPN과 MAP-Elites를 결합한 음향 발견. https://arxiv.org/abs/2606.09780
5. Steinberg VST3 SDK 및 개발 문서. https://github.com/steinbergmedia/vst3sdk ; https://www.steinberg.net/developers/vstsdk/ ; https://steinbergmedia.github.io/vst3_dev_portal/
6. Steinberg automation 기술 문서. https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical%2BDocumentation/Parameters%2BAutomation/Index.html
7. NIH-plug 라이선스 안내. https://github.com/robbert-vdh/nih-plug

이들은 핵심 아이디어의 선행성을 보여준다. GENESIS 조합의 세계 최초 여부는 확인하지 않았으며 특허·시장 조사는 별도 진행한다. 차별화 가설은 구조 자체의 생태적 진화, 탐색 정책의 지속적 개선, 독립 DAW 실행, 재현 가능한 종 공유 및 Renat의 실제 구조 편집을 한 악기에서 통합하는 데 있다.

## 15. 개발 에이전트 착수 지시

독립 저장소에서 본 문서를 읽고 P0 수직 경로부터 구현한다. 먼저 호스트와 무관한 typed DSP graph의 최소 실행을 만들고 deterministic offline WAV와 테스트를 제공한다. 이후 P1에서 공식 SDK 및 Rust wrapper 후보를 라이선스/호환성/실시간 안전성 기준으로 비교한 ADR을 작성하고 실제 VST3 산출물을 제공한다. P2 이후 자율 진화와 자기개선은 이 공통 core 위에 쌓는다. 파일과 비용·권한·라이선스를 임의 결정하지 말고, 승인 전 main에 병합하지 않는다. Renat 연동은 기존 프로그램의 원문 명세·최신 브랜치와 호환 계약을 확인한 후 독립 PR로 수행한다. 매 단계에서 재현 명령·테스트 결과·미검증 목록을 기록한다. 계획이나 문서만 작성한 것을 구현 완료라고 하지 않는다.
