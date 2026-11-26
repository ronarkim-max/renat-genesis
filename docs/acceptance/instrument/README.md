# 듀엣 악기 검증 기록

P0 기준 커밋은 `5e69834`이다. 구현과 시험은 Codex가 수행했다. 독립된 아티스트 청취, Windows 장치 및 Ableton Live 세션은 검증 대기다. 이번 판정은 아래에 명시한 개별 기능을 대상으로 한다.

| 시험 | 판정 | 관찰 |
|---|---|---|
| 독립 Linux x86-64 VST3 | PASS | Release ZIP을 풀어 공식 Steinberg SDK 3.8.1 build 84 validator로 다시 검사했다. 종합 47 passed, 0 failed. 32-bit float stereo, MIDI 채널 1, 정수 8–384 kHz 지원. validator의 64-bit 처리 항목은 미지원이며 네 개의 비표준 샘플레이트 요청은 거부됐다. [로그](validator.log) |
| X11 에디터 | PASS | 공식 editorhost에서 828 × 496 화면을 확인했다. 별도 X11 호스트에서 네 컨트롤의 begin/perform/end를 확인했다. 같은 컨트롤러에서 창을 닫고 다시 열었을 때 편집값과 화면 픽셀이 일치했다. 호스트가 초기값을 복원한 화면도 원본과 일치했다. 배율을 150%, 100%로 순차 변경하고 정상 종료했다. [호스트 화면](editor.png) |
| 실제 DSP 구조 전환 및 공생 | PASS | 동일한 MIDI·출력 게인에서 coupling만 변경한 출력 차이 RMS 0.00905617. topology만 전환한 차이 RMS 0.00642648. 부모에서 자식으로 바꿔도 유지 중인 음이 재트리거되지 않고, 다시 부모로 돌렸을 때 원본 경로로 복귀하는 것을 시험했다. |
| 프로젝트 recall 및 MIDI | PASS | 16바이트 상태, 새 인스턴스 복원과 128/512샘플 분할에서 4마디 연주 출력 일치. 잘린 상태 거부 후 원본 상태 유지, 재생 위치 이동, CC64 키업 유지 및 페달업 릴리스 확인. [호스트 로그](verified-host.log) |
| Rust 회귀 | PASS | 워크스페이스 릴리스 기능 시험 18개, fmt 및 Clippy 통과. 노트 스틸, 교배 전환, reset, 릴리스 처리 중 힙 할당·해제 0회. 두 P0 WAV 해시 보존. [로그](rust-tests.log) |
| Windows | BLOCKED | Rust 정적 DSP 라이브러리를 x86_64-pc-windows-gnu로 교차 빌드하고 COFF 및 ABI 심볼을 확인했다. MinGW의 편집기 빌드는 VSTGUI Win32 구현이 요구하는 Microsoft Concurrency Runtime의 ppltasks.h가 없어 중단됐다. MSVC용 Actions 워크플로와 빌드 지침을 추가했다. |
| Windows 호스트·청취 | NOT RUN | Windows VST3 산출물, Ableton 스캔/연주/프로젝트 재열기, ASIO 드롭아웃 및 직접 청취. 고음역 PM 및 링 변조의 앨리어싱과 다양한 MIDI 컨트롤러의 연주성도 추가 평가 대상이다. |

Linux x86-64, Intel Xeon Platinum 8573C, 2 vCPU 할당, Rust 1.85.1. 실제 번들에서 생성한 48 kHz stereo PCM24 데모는 8.5초, peak 0.228732, RMS 0.043352, SHA-256 `b8f2da90e4c6f43e628bebc818bba1941f128f7f4406984afe23f60b91fa35b7`이다. 의존성 고지를 포함한 Linux ZIP SHA-256은 `138a345170f333eace83bec4c9df6d7cf4cd5e38b9341f40277da6197a22e71e`이다.

## 수정한 실패

최초 validator 통과 뒤 editorhost에서는 창을 열 때 XCB 연결이 초기화되지 않아 충돌했다. Linux 뷰가 X11 FrameConfig와 호스트 이벤트 루프를 전달하도록 수정했다. 사용자 조작 시험 중 테스트 호스트의 참조 카운트가 수명 계약을 위반한 것도 고친 후 종료까지 재시험했다. Rust 의존성 고지 파일의 1980년 이전 타임스탬프로 ZIP 생성이 실패해, ZIP 범위 내로 타임스탬프를 변환하고 모든 파일을 작성한 후에만 결과를 게시하도록 수정했다.

## 성능

48 kHz, 128샘플, 8음, 실제 번들의 SDK kRealtime 인메모리 시험에서 4초간 1,500블록의 p99 458.304 µs, p99.9 1,186.42 µs, 최대 1,539.96 µs, 예산 초과 0회였다. 별도 Rust 처리 루프에서 동시 컴파일 부하가 있었던 3,750블록은 179회 예산을 초과했다. 같은 조건에서 컴파일 부하가 줄어든 뒤 3,750블록의 최대값은 1,708.008 µs, 예산 초과는 0회였다. 실시간 오디오 장치의 드롭아웃 수치는 측정하지 않았다.

첫 장시간 시험은 같은 8음을 끊김 없이 30분 분량으로 실행했다. 675,000블록 중 189회가 2.667 ms를 넘었다. p99 505.662 µs, p99.9 1,555.38 µs, 최대 25.483 ms였다. 이 환경에서 벽시계 기준 예산 초과 0회 목표는 **FAIL**이다. [장시간 측정 로그](soak.log)
