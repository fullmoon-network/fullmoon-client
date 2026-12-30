# Replay Studio Status

- 기준일: 2026-12-30
- 레인: `/mnt/ssd240/lane-fullmoon-replay`
- 브랜치: `feat/clips-replaymod-studio`
- 릴리즈 격리: **12/31 릴리즈(`release/client-1231-rc`)와 완전 별개.** 메인 저장소, Oracle, 타 레인 수정 없음.
- 설계 문서: [`docs/REPLAYMOD_STUDIO.md`](docs/REPLAYMOD_STUDIO.md)

## 마일스톤

| 단계 | 내용 | 상태 |
| --- | --- | --- |
| **R1** | 안전한 ReplayMod 자동 탐색·ZIP 파싱·무손실 마커/카메라 프리셋 편집·IPC·Studio 연동 계약·검증 | **구현·검증 완료** |
| **R2** | 배그 리플레이식 원클릭 리플레이 라이브러리 UI, 하이라이트 점프, 프리셋 카드, Studio 보내기 | 설계 완료 / 구현 대기 |
| **R3** | `.mcpr` 구간 영상화 → Studio 미디어 빈 → 타임라인 마커 → MP4 내보내기 완전 연동 | 설계 완료 / 구현 대기 |
| **R4** | 대용량 성능, 버전/플랫폼 호환, 복구 시나리오, 접근성, 별도 릴리즈 승인 | 설계 완료 / 구현 대기 |

## R1 완료 범위

- [x] `docs/REPLAYMOD_STUDIO.md`에 R1–R4 설계·UX 원칙·호환 메모 정리
- [x] `replay_recordings/*.mcpr` 및 `replay_videos/*.mp4` 자동 탐색
- [x] ZIP 경로 탈출·중복 엔트리·심볼릭 링크·ZIP bomb 방어
- [x] `metaData.json`, `markers.json`, `timelines.json`, 썸네일 안전 파싱
- [x] Fullmoon 하이라이트 이벤트 → `.mcpr` 마커 주입(기존 마커 보존, 중복 방지)
- [x] 원클릭 카메라 프리셋 4종 → ReplayMod 메인 타임라인 키프레임 생성
  - 3인칭 궤도(`orbit`)
  - 팔로우(`follow`)
  - 시네마틱 팬(`cinematic-pan`)
  - 슬로우 줌(`dramatic-zoom`)
- [x] 최초 원본 `<recording>.mcpr.bak` 백업 + 임시 ZIP 검증 + 원자적 교체
- [x] `recording.tmcpr` 및 미변경 ZIP 엔트리 raw copy 무손실 보존
- [x] Tauri IPC 명령 6개 등록
- [x] `launcher/src/core/bindings.ts`, `tauriCore.ts`, `mockCore.ts` 동기화
- [x] Studio 미디어 빈 + `StudioMarker` 연동 계약(`ReplayStudioHandoff`)
- [x] 실제 유효 `.mcpr` ZIP 픽스처: `launcher/src-tauri/tests/fixtures/replaymod-valid.mcpr`
- [x] Rust 단위·왕복 테스트, Node 계약 테스트, TypeScript 검사

## R1 공개 계약

Tauri IPC:

```text
replaymod_list
replaymod_inspect
replaymod_thumbnail
replaymod_apply_preset
replaymod_inject_highlights
replaymod_send_to_studio
```

TypeScript `PinionCore`와 `MockCore`도 같은 6개 메서드를 노출한다. `ReplayStudioHandoff`는 렌더 영상용 `mediaBin`과 Studio 타임라인 마커용 `markers`를 함께 반환한다.

## 검증

```bash
cd launcher/src-tauri
CARGO_TARGET_DIR=/mnt/ssd240/build/fullmoon-replay/cargo-target \
  cargo test --offline -j 2 replaymod

cd launcher
npm test
npx tsc --noEmit
```

- 테스트 증거: `/mnt/ssd240/evidence/fullmoon-replay/`
- 빌드 타깃: `/mnt/ssd240/build/fullmoon-replay/cargo-target`
- 픽스처 검증: `unzip -t launcher/src-tauri/tests/fixtures/replaymod-valid.mcpr`

## R1 이후 제약

- R1은 `.mcpr` 패킷 스트림을 해석하지 않으므로 플레이어 추적 카메라는 R3에서 엔티티/좌표 추출과 함께 정교화한다.
- `.mcpr` 자체는 Studio가 직접 재생할 수 있는 미디어가 아니다. R1의 handoff는 마커와 계약을 준비하고, `.mp4`는 즉시 미디어 빈으로 가져온다. `.mcpr` 영상화는 R3 범위다.
- R2 UI는 아직 추가하지 않았다. R1은 UI가 바로 붙을 수 있는 IPC·mock·타입 계약과 무손실 코어를 제공한다.
- 12/31 릴리즈 브랜치로의 이식/병합은 별도 승인 없이 수행하지 않는다.
