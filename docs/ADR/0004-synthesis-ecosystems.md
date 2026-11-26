# GENESIS의 연주 화면과 합성 생태계

## 결정과 기준점

[Issue #3의 2026-11-26 22:55 UTC 수정본](https://github.com/ronarkim-max/renat-genesis/issues/3)을 제품 UX 정본으로 적용한다. 연주자는 패치를 고르고 음표를 입력한 뒤 엔진의 색, 상호작용, 엔벌로프, 변조 경로와 공간을 제어한다. 상세 구조를 열 때는 같은 음색을 구성한 유전자와 연결을 편집한다. Lux Cache를 언급한 의도는 음향 실험의 깊이다. P0–P6 수용 조건은 두 명세와 함께 유지한다.

[PR #2의 53bcd35](https://github.com/ronarkim-max/renat-genesis/pull/2)는 PM/ring 두 부모와 특정 교배 결과를 실행했다. 표준 MIDI와 샘플 단위 자동화, Linux에서 확인한 클래스 ID·프로젝트 복원·오디오 결과를 Duet으로 보존한다. 초기 세 노브와 고정된 세 엔진은 이 패치의 구현에 속한다.

## 연주, 생성, 보존의 경계

- **연주** — MIDI와 호스트 자동화 → 선택한 생태계 → 독립된 다성 보이스와 정적 타입으로 컴파일한 연산자 → 개체 간 이전 샘플 전달 → 공통 필터·드라이브·스테레오 딜레이. 준비된 뱅크의 비선택 패치는 오디오를 계산하지 않는다. 사용 중인 패치의 수동 교배 전환에는 준비된 자식의 연주 비용이 포함된다. 개체의 자원 상태는 샘플 시계에서 계산하며 이웃 신호에 대한 반응을 바꾼다.
- **구조 편집** — 패치에는 개체별 실행 그래프·ADSR 대상 노드·게인·팬, 방향과 가중치가 있는 연결, 행동 형질, 종자와 교배 위치가 들어간다. 같은 이름의 패치도 이 구조를 편집해 다른 파일에 저장할 수 있다. 기본 라이브러리에서 다른 음색을 선택하는 것과 후보를 만들어 채택하는 것은 별개의 연산이다.
- **발견** — 오디오 스레드 밖에서 타입 호환 변이·교배, 고정 MIDI 시험, 음향 특징 추출, 원본과 분리한 후보 저장을 실행한다. 창작자가 명시한 피드백만 개인 기록에 넣는다. 별도의 탐색 실험은 개인 점수를 읽지 않는다. 새 정책의 채택 여부에는 사전 등록한 다중 seed 비교를 사용한다.
- **호스트 상태** — 기존 Duet의 안정된 ID와 RGSI v1 복원을 유지한다. 일반 공장 프로젝트는 버전 고정 뱅크와 자동화 값으로 복원한다. 편집한 생태계는 프로젝트 안에 넣어 실행에 필요한 정보를 함께 전달한다. 메모리에서 연주 중인 필터·잔향의 중간 샘플 위치 복원은 별도 수용 조건이다.
- **리소스** — 이번 그래뉼러 소스는 프로그램이 생성하는 256 ms 샘플이다. 외부 샘플은 추후 권한·자산 해시·누락 시 오류를 포함한 교환 규격에서 다룬다. 현재의 2–4개체, 개체당 8보이스, 최대 32노드 제한은 이번 준비기와 검증 예산이다. 향후 확장성은 전환 중 이중 실행까지 측정해 결정한다.

## 연구에서 가져온 설계 판단

| 자료 | GENESIS에 적용한 판단 |
|---|---|
| [Lux Cache의 sample studio+](https://luxcache.com/shop/sample-studio), [Lux Cache의 공개 워크숍 목록](https://www.patreon.com/cw/luxcache/sitemap) | 시간, 음높이, 스펙트럼을 독립적으로 다루는 제작법을 검토했다. 여기서는 하나의 색 조절이 현재 발음 가족의 물리적 인자에 작동하고, 실제 연주 결과를 저장해 비교할 수 있게 했다. |
| [Sumu, Madrona Labs](https://madronalabs.com/products/sumu?locale=us) | 부분음 합성과 FM의 결합 사례다. GENESIS에서는 부분음의 비조화 분포와 이웃 개체의 연산 출력을 교배 가능한 그래프 안에서 만난다. 소스 분석·재합성은 후속 연구다. |
| [Julius O. Smith, Modal Expansion](https://dsprelated.com/freebooks/pasp/Modal_Expansion.html) | 가진 신호와 공진체의 극을 분리한다. 공진 모드에 같은 음높이를 공급해도 이웃 신호에 따라 드론과 타격의 결과가 달라진다. |
| [Mutable Instruments Clouds의 그래뉼러 프로세서](https://github.com/pichenettes/eurorack/blob/master/clouds/dsp/granular_processor.cc) | 기존 임베디드 DSP의 제한된 버퍼 사용을 조사했다. GENESIS의 샘플·그레인·윈도·룩업 테이블은 직접 구현했다. 해당 제품의 코드·하드웨어 자산을 배포물에 넣지 않았다. |
| [Mouret & Clune, MAP-Elites](https://arxiv.org/abs/1504.04909), [Cully, Multi-Emitter MAP-Elites](https://arxiv.org/abs/2007.05352) | 스펙트럼 중심과 평탄도로 기술공간을 나눈다. 탐색 연산 선택을 학습시키되 각 정책의 커버리지·실패·비용을 각각 기록한다. 실험 결과가 나쁠 때 기준을 사후 변경하지 않는다. |

기존 SDK, VSTGUI와 고정 Cargo 의존성을 사용한다. 새로운 유료 서비스, 외부 음원 라이선스 또는 제품 배포 정책은 도입하지 않았다.

## 구현 순서와 남은 수용 조건

| 순서 | 이번 통합 경로 | 다음 수용 조건 |
|---|---|---|
| W0 · P0/P1 | Duet 회귀 샘플·클래스 ID·구형 상태, 범용 IR 및 독립 연주 화면 | 모든 배포판에서 과거 프로젝트 회귀와 버전 호환 |
| W1 · P1/P2 | 여섯 창작 패치, 실제 커플링·교배 청취 전환, ADSR/필터/모듈레이션/FX, 호스트 복원 | 모든 엔진의 세부 인자에 대한 네이티브 편집, 개체 solo, 오디오 장치에서 제로 드롭아웃 |
| W2 · P2/P3/P4 | 구조 변이, 행동 형질, 음향 특징 아카이브, 취향과 분리한 정책 시험 | VST 내부 후보 탐색·분기 히스토리·장기 라이브러리와 보호 편집, 동일 예산의 재현 가능한 개선, 아티스트 블라인드 평가 |
| W3 · P5/P6 | 휴대 가능한 실행 그래프 및 양방향 파일 편집 | Renat 실제 임포트·편집·역수출 및 렌더 대조, 행동 규칙과 새 DSP 연산자 제안·격리 검증·등록, Windows/MSVC 및 Ableton 실측 |

Renat main의 브라우저 오디오 경로는 AudioWorklet을 사용하며, 프로젝트의 독자적인 음악 엔진과 진행 중인 음악·탐색 PR들이 있다. 현재 검사한 본체 코드에서 GENESIS 패치를 VST3 또는 공유 코어로 실행하고 역수출하는 증거는 확보하지 못했다. 이 브랜치의 파일 변환만으로 P5를 통과 처리할 수 없다. [본체 오디오 엔진](https://github.com/ronarkim-max/creative-workstation/blob/main/app/src/app/audio-engine.ts) · [본체 개발 지침](https://github.com/ronarkim-max/creative-workstation/blob/main/AGENTS.md) · [탐색 설계 PR](https://github.com/ronarkim-max/creative-workstation/pull/121)
