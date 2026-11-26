# GENESIS 수용 조건 기록

현재 0.3 통합판의 P0–P6 판정과 실측은 [최신 검증 기록](synthesis/README.md)에 있다. 아래 표는 P0 및 Duet 당시의 기준선이다.

기준 커밋 `000f88e6be245f7ae699bbb5bea3c1368a51245d`. 아래 구현 증거는 이 문서를 포함하는 P0 변경 세트 기준이다. Linux x86_64, Intel Xeon Platinum 8573C, Rust 1.85.1.

| ID | 판정 | 구현 및 증거 |
|---|---|---|
| AC-P0-01 | PASS | FM/PM 및 링 변조 그래프 검증·실행. 잘못된 포트, 타입, NaN, zero-delay cycle, 크기 초과 오류 시험. 정렬 전후 정규 해시 일치. |
| AC-P0-02 | PASS | A4(440 Hz) 양의 방향 영점 교차 측정, 44.1/48/96 kHz에서 ±1 Hz 허용 범위. Note On 시점, release 및 무음 복귀 검사. |
| AC-P0-03 | PASS | 공통 MIDI 입력, stereo PCM16, 48 kHz, 1초. 그래프 구성 및 음량 정규화 스펙트럼 확인. 코사인 유사도 0.234872, 통과 기준 <0.90, 출력 가드 0회. |
| AC-P0-04 | PASS | 동일 seed의 noise 반복과 seed 변화 확인. 두 패치의 반복 및 64/128/512/1024 샘플 블록 분할과 단일 블록 실행 결과가 f32 값 단위로 일치. 44.1/48/96 kHz에서 실행. 플랫폼 간 재현성은 NOT RUN. |
| AC-P0-05 | PASS | 보이스 합과 단독 렌더를 비교해 상태 독립성 확인. 9번째 노트가 가장 오래된 유지 보이스를 탈취하고 All Notes Off 후 보이스가 모두 해제됨. |
| AC-P0-06 | PASS | fmt, Clippy, 기능 테스트 7개. 릴리스·폴리포니·보이스 스틸 중 테스트 할당기 호출 0. 오프라인 벤치마크는 아래 참조. |
| AC-P0-07 | PASS | `bash scripts/p0-smoke.sh`가 WAV 두 개와 수치 검증을 생성. 직접 청취는 NOT RUN. |
| AC-P1 | 부분 PASS / BLOCKED | Linux VST3 validator, 에디터 조작·재열기, 프로젝트 복원·오프라인 바운스 통과. 실제 Windows/Ableton 검증 BLOCKED. [번들 검증](instrument/README.md) |
| AC-P2 | 부분 PASS / NOT RUN | 두 종의 오디오 상호 변조, 고정된 한 쌍의 서브그래프 교배 및 수동 전환·원본 복원 확인. 생애주기, 사용자 잠금, 1,000회 변이/교배 시험은 NOT RUN. |
| AC-P3 | NOT RUN | 동일 렌더 예산의 QD 베이스라인 비교와 후보 복원 대기. |
| AC-P4 | NOT RUN | 독립 취향/발견 정책, 평가 seed 사전 등록, 롤백과 격리 시험 대기. |
| AC-P5 | BLOCKED / NOT RUN | 본체 저장소 변경은 별도 승인. 구조 교환·실제 양방향 실행 검증 대기. |
| P6 | NOT RUN | 선행 단계, DSL 격리 검증 및 기존 프로젝트 호환성 시험 대기. |

| 파일 | Peak | RMS | SHA-256 |
|---|---:|---:|---|
| `artifacts/p0/fm.wav` | 0.325877 | 0.084167 | `116b871717c354c23763a35e8634719995d2c073fa679df11c831987ab6e7680` |
| `artifacts/p0/ring.wav` | 0.201880 | 0.041181 | `8bcb32778df34465afa410eae7557e79e360256cae6deae1bdd5945629187af6` |

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
bash scripts/p0-smoke.sh artifacts/p0
cargo test --release --locked -p genesis-core --test p0 benchmark_eight_voices -- --ignored --nocapture
```

릴리스 벤치마크는 링 변조 패치, 48 kHz / 128 samples / 8 동시 보이스, 출력 기준 10초(3,750 블록), 호스트·워커 없이 실행했다. p99 153.813 µs, p99.9 480.092 µs, 최대 1,760.480 µs, 2,666.667 µs 예산 초과 0회. Linux 가상 환경의 오프라인 측정이며 오디오 장치나 30분 Ableton 측정은 NOT RUN이다. CI는 WAV와 테스트 로그를 `p0-dsp-evidence` 아티팩트로 저장하도록 구성했다.

초기 기본 셸에서 GitHub 복제가 프록시 연결 오류로 실패해 GitHub 커넥터로 문서를 읽고 작업별 네트워크 권한으로 저장소를 복제했다. 블록 테스트의 첫 실행은 96 kHz에서 유지 구간이 5.3 ms로 설계된 12 ms attack보다 짧아 출력 임계값에 실패했다. 같은 임계값과 블록 매트릭스를 유지하고 노트 유지·기록 길이를 늘린 뒤 재실행했다.

- GitHub Actions는 BLOCKED다. [PR 실행 45904307351](https://github.com/ronarkim-max/renat-genesis/actions/runs/45904307351)의 job annotation은 결제 실패 또는 지출 한도 때문에 러너가 시작되지 않았다고 보고했다. 이 실행에서 step 로그와 아티팩트가 생성되지 않았다.
- 로컬 릴리스 CLI에서 같은 조건의 128 및 1024샘플 블록 WAV를 각각 생성한 뒤 `cmp`로 두 파일 모두 바이트 일치를 확인했다. 로컬 로그는 `artifacts/p0/tests.log`, `artifacts/p0/render.log`에 있다.
- 구현 및 최초 테스트 증거 커밋은 `42f8eaf22dbfed25f4395e8b4f133491940da518`이다.
