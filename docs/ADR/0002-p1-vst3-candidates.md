# ADR 0002 — P1 VST3 후보 비교

상태는 제안이다. 공식 SDK와 얇은 C ABI 어댑터를 P1 검증 기준으로 제안한다. 이 브랜치에는 SDK 소스와 플러그인 의존성을 추가하지 않았다.

| 후보 | 고정 참조 및 라이선스 | 검증과 유지보수 |
|---|---|---|
| Steinberg VST3 SDK + C ABI | v3.8.1_build_84, `3cdf9ca5d1f5b1b21e0a86832aa4abe55607bd96`. MIT 고지 포함 의무. VST 브랜드 규칙 별도. | 공식 validator, 테스트 호스트, 예제, 편집기 API 제공. CMake/MSVC와 Rust static lib 연결, 버퍼 경계와 인스턴스 수명을 자체 구현해야 한다. |
| NIH-plug VST3 | `de421011f41a6d10fc8c7a6084e4f4dee0143683`. 프레임워크 ISC, 해당 VST3 export의 바인딩 GPLv3 의무는 프로젝트 문서에 명시. | Rust 중심의 호스트 래핑으로 초기 통합 비용을 줄일 수 있다. 플러그인 배포 라이선스에 영향이 있어 채택 보류. 공식 validator와 실제 Ableton 검증은 이 경로에서도 필요하다. |

공식 SDK 경로의 초기 경계는 준비/파괴를 non-RT로 두고 처리 중에는 MIDI sample offset, 스테레오 포인터, 프레임 수만 전달하는 것이다. 호스트 수명주기, 다중 인스턴스, 저장/복원과 편집기 재열기를 별도로 검증한다. Windows x64 MSVC 기준 빌드와 채택 SDK의 하위 모듈 커밋 고정은 실제 통합 단계에서 수행한다.

- [Steinberg SDK 3.8.1 README 및 배포 안내](https://github.com/steinbergmedia/vst3sdk/blob/3cdf9ca5d1f5b1b21e0a86832aa4abe55607bd96/README.md)
- [Steinberg SDK 3.8.1 LICENSE](https://github.com/steinbergmedia/vst3sdk/blob/3cdf9ca5d1f5b1b21e0a86832aa4abe55607bd96/LICENSE.txt)
- [NIH-plug README와 VST3 배포 라이선스](https://github.com/robbert-vdh/nih-plug/blob/de421011f41a6d10fc8c7a6084e4f4dee0143683/README.md#licensing)
