# Replay Studio Status

- 기준일: 2027-01-02
- 레인: `/mnt/ssd240/lane-fullmoon-replay`
- 브랜치: `feat/clips-replaymod-studio`
- 릴리즈 격리: **12/31 릴리즈(`release/client-1231-rc`)와 완전 별개.** 메인 저장소, Oracle, 타 레인 수정 없음.
- 설계 문서: [`docs/REPLAYMOD_STUDIO.md`](docs/REPLAYMOD_STUDIO.md)

## 마일스톤

| 단계 | 내용 | 상태 |
| --- | --- | --- |
| **R1** | 안전한 ReplayMod 자동 탐색·ZIP 파싱·무손실 마커/카메라 프리셋 편집·IPC·Studio 연동 계약·검증 | **구현·검증 완료** |
| **R2** | 배그 리플레이식 원클릭 리플레이 라이브러리 UI, 하이라이트 점프, 프리셋 카드, Studio 보내기 | **구현·검증 완료** |
| **R3** | 선택적 Fabric ReplayMod 브리지(하이라이트 마커·카메라 프리셋 로컬 이벤트 기록)와 ReplayMod 미설치 완전 무영향 검증 | **구현·검증 완료** |
| **R4** | 인게임 브리지 UI 원클릭 연결, `.mcpr` SHA-256 무손실 왕복 실측, 1인칭·3인칭 멀티캠 Studio 실제 FFmpeg 렌더 검증 | **구현·검증 완료** |
| **R5** | 대용량 성능·캐시, 버전 호환 매트릭스, 복구 시나리오, 접근성, 별도 승인·릴리즈 노트 초안 | **구현·검증 완료** |
| **R6** | ReplayMod→Studio 절단 MP4 인계 검증, 유니코드 경로·기존 복구·취소 경로 안정성 재검증 | **구현·검증 완료** |
| **R7** | ReplayMod→Studio 프록시 트랜스코드 취소·시간 초과 시 부분 임시 MP4 잔여물 정리 안정화 | **구현·검증 완료** |
| **R8** | ReplayMod 다중 동시 인계 시 Studio 미디어 레지스트리 유실 경합 보호 | **구현·검증 완료** |
| **R9** | Studio drawtext 폰트 경로 FFmpeg 2단계 이스케이핑(한글·공백·특수문자·백슬래시) 안정화 | **구현·검증 완료** |
| **R10** | `.mcpr` `markers.json` 개별 손상/필드 누락 항목 복구와 무손실 보존, Studio 인계·실제 FFmpeg 멀티캠 검증 | **구현·검증 완료** |
| **R11** | Studio 이미지 입력의 FFmpeg `image2` 패턴 오인식(한글·공백·대괄호·특수문자 경로) 수정, 가져오기·프레임·프록시·자막·출력 실측 | **구현·검증 완료** |
| **R12** | ReplayMod 멀티캠/키프레임 타임라인 편집의 0초 미만·클립 길이 초과 타임스탬프와 역순 구간(start ≥ end)이 렌더 크래시·빈 출력으로 이어지던 zoompan pre-fit/pad 결함 수정, 실제 FFmpeg/ffprobe 검증 | **구현·검증 완료** |
| **R13** | Studio 타임라인에서 원본보다 길게 늘린 미디어 클립의 후반부가 내보내기에서 캔버스 배경으로 사라지던 freeze/tpad 불일치 수정, 실제 FFmpeg/ffprobe 검증 | **구현·검증 완료** |
| **R14** | Studio 자동 크로스페이드가 2초 초과 겹침에서도 프리뷰는 2초·내보내기는 겹침 전체(최대 5초)로 렌더되던 프리뷰/내보내기 페이드 불일치 수정, 실제 FFmpeg/ffprobe·픽셀 검증 | **구현·검증 완료** |
| **R15** | Studio 16:9 프로젝트에서도 배경 블러 토글이 내보내기에는 적용되지만 프리뷰에서 9:16으로 제한되어 누락되던 프리뷰/내보내기 불일치 수정, 실제 StudioPreview 렌더·FFmpeg/ffprobe·픽셀 검증 | **구현·검증 완료** |
| **R16** | ZIP 구조만 정상인 손상 백업을 원본 복원 시 현재 정상 리플레이에 덮어쓴 뒤 오류를 반환하던 데이터 손실 수정, 교체 전 리플레이 읽기 검증·6종 백업 거부·바이트/SHA-256 보존·정상 재시도 검증 | **구현·검증 완료** |

## R1 완료 범위

- [x] `docs/REPLAYMOD_STUDIO.md`에 R1–R5 설계·UX 원칙·호환 메모 정리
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

## R2 완료 범위

- [x] 왼쪽 레일·클립 화면·Fullmoon Clip Studio 상단에서 **리플레이** 화면으로 바로 이동
  - 커맨드 팔레트에도 `리플레이` 화면 등록
  - Studio는 `document.body` 포털로 열어 레일·상단바·독 위에 전체 화면으로 표시
- [x] 자동 탐색 카드 라이브러리: 실제/생성 썸네일, 제목, 길이, 서버/출처, 하이라이트 개수
- [x] 선택 리플레이 덱: 큰 미리보기, 현재 장면 표시, 하이라이트 타임바, 점프 칩
  - 포인터 드래그/클릭과 Arrow/Home/End 키보드 이동
  - 마커와 점프 칩의 선택 상태 동기화
- [x] 원클릭 카메라 프리셋 4종: 3인칭 궤도, 팔로우, 시네마틱 팬, 슬로우 줌
  - 확인 모달 없이 즉시 적용, 활성 카드·완료 문구 표시
  - 원본 백업이 있으면 `원래 카메라로 되돌리기` 제공
- [x] 구간 지정: 타임바의 `전체 구간` 팝오버에서 시작/끝 슬라이더로 구간 선택
  - 선택 구간을 타임바 위에 표시하고, 적용한 프리셋을 해당 구간에만 반영
  - `전체 구간으로` 되돌리기, 적용 완료 문구에 구간(00:08–00:19) 표시
- [x] `Fullmoon Clip Studio로 보내기` 원클릭 연동
  - 완성 영상: 미디어 빈 자산 1개 + 첫 비디오 트랙 클립 1개로 프로젝트 생성
  - 녹화 리플레이: `1인칭 캠`·`3인칭 캠` 멀티캠 트랙과 하이라이트 마커가 같은 시간축에 정렬된 5트랙 Studio 프로젝트 생성(가짜 미디어 생성 없음)
  - 마커가 클립보다 긴 녹화 프로젝트에서도 프리뷰 총 길이가 프로젝트 길이와 일치
  - Studio 진입 시 성공 안내와 `리플레이` 복귀 버튼 제공
- [x] 빈 상태·불러오기 실패·열 수 없는 리플레이·읽기 전용/권한 오류·재시도·폴더 열기 문구
- [x] 한국어/영어 레이아웃 문구에서 파일 확장자·JSON·키프레임·쿼터니언·타임라인 같은 구현 용어 0건
- [x] 1600×1000·1280×800, 다크/라이트 4개 조합 headless Chromium 캡처에서 가로 넘침 0건
- [x] 키보드 전용 흐름과 녹화/영상 양쪽 Studio 인계 자동화 검증
- [x] headless Chromium 캡처 증거를 사용자 측 Gemini 멀티모달 시각 비평용으로 저장(외부 디자인 모델 호출·비평 문서 작성은 사용자 지침으로 생략)

## R3 완료 범위

- [x] 인게임 Fabric 모드 구조 파악: `PinionClient.onInitializeClient()` → `ReplayBridgeBootstrap.register()`
- [x] **ReplayMod 미설치 완전 무영향** 게이트
  - `FabricLoader.getInstance().isModLoaded("replaymod")`를 가장 먼저 확인하고 즉시 반환
  - 키 바인딩 등록·틱 리스너·디렉터리 생성·클래스 탐색이 모두 일어나지 않음
  - ReplayMod는 하드 의존성이 아니라 `fabric.mod.json`의 `suggests`에만 존재
  - 소스 어디에도 `import com.replaymod` 없음. ReplayMod 클래스 이름은 `ReplayBridgeProbe`의 문자열 상수에만 존재하고 `Class.forName(name, false, loader)`로 탐색
  - `ClassNotFoundException`·`LinkageError`·`SecurityException`·probe 예외는 모두 "없음"으로 저하(크래시 0)
  - 브리지는 스레드·타이머·열린 핸들을 소유하지 않음
- [x] 선택적 로컬 브리지 파일 계약(protocol 1)
  - `<instance>/minecraft/pinion/replaymod-bridge/state.json`
  - `<instance>/minecraft/pinion/replaymod-bridge/events.jsonl` (append-only NDJSON, 줄당 4 KiB, 최대 2000줄)
  - 이벤트 타입: `bridge_ready`, `highlight`, `preset_request`
  - `seq` 세션 간 이어쓰기, 손상된 줄 건너뛰기, `kind`/`label` 런처와 동일한 정규화
- [x] 인게임 이벤트 기록
  - ReplayMod가 있을 때만 `F9` 하이라이트 표시, `F10` 카메라 프리셋 순환 키를 등록
  - 다른 모듈이 호출할 수 있는 `ReplayBridgeBootstrap.recordHighlight(...)` / `requestPreset(...)` 공개 API
- [x] 런처 Rust(`replaymod.rs`) 연동
  - `bridge_snapshot_in`: 크기 상한·심볼릭 링크 거부·꼬리 읽기·외부 protocol/손상 줄 무시, 브리지 미존재 시 `active: false`
  - `apply_bridge_in`: `atMs − metaData.date`로 리플레이 구간 정렬(구간 밖 무시, `date` 없으면 `offsetMs` 사용), 하이라이트는 기존 무손실 마커 주입, 최신 프리셋 요청은 기존 무손실 프리셋 타임라인 경로로 적용
  - `recording.tmcpr` raw copy·`.bak`·원자적 교체 불변식 재사용. 브리지가 없으면 아무것도 쓰지 않음
  - Tauri IPC 2개 추가: `replaymod_bridge_status`, `replaymod_bridge_apply`
- [x] TS 계약: `ReplayBridgeEvent`, `ReplayBridgeSnapshot`, `ReplayBridgeApplyResult` + `PinionCore`/`TauriCore`/`MockCore`
- [x] 공유 픽스처(`tests/fixtures/replaymod-bridge-events.jsonl`, `replaymod-bridge-state.json`)를 Java와 Rust 테스트가 함께 파싱하는 교차 언어 계약
- [x] Java 단위 테스트: 미설치 게이트(probe 0회·파일 0개·20만 회 no-op), probe 예외 저하, 실제 클래스패스에서 ReplayMod 없음 확인, 세션 재개, 손상 스풀, 읽기 전용 디렉터리
- [x] 증거: `/mnt/ssd240/evidence/fullmoon-replay/r3/`

## R4 완료 범위

- [x] R3 인게임 브리지 IPC를 Replay UI에 자연스럽게 연결
  - 선택한 녹화에 `게임 중 표시`가 있을 때만 화면 상단에 원클릭 `게임 중 표시 불러오기` 버튼과 개수 배지 표시
  - 표시가 없거나 ReplayMod가 없는 환경에서는 버튼·문구·추가 레이아웃이 전혀 생기지 않음
  - `replaymod_bridge_status`로 상태를 읽고, `replaymod_bridge_apply`로 하이라이트·카메라·구간을 한 번에 반영
  - 적용 후 마커·점프 칩·타임바·카메라 프리셋·원래 카메라 복원 버튼·완료 문구를 즉시 갱신
  - 한국어/영어 해요체 카피, 구현 용어(`브리지`, `이벤트`, `IPC`, `JSON`, 키프레임 등) 0건
- [x] 실제 `.mcpr` 픽스처 무손실 왕복 실측
  - 원본 SHA-256 `796479c749c95feb3d731dc2d4d059b69a2a99d5295ce83f3ac5a1a71290a899`
  - 공유 브리지 픽스처의 하이라이트 2개와 `follow` 카메라·구간을 주입한 뒤 수정본 SHA-256이 달라짐을 확인
  - `.bak`이 원본 바이트와 SHA-256 100% 일치하고, `restore_camera_in` 복구 후 레코딩 파일도 원본 바이트·SHA-256 100% 일치
  - Rust 테스트: `r4_bridge_roundtrip_restores_original_mcpr_bytes_and_sha256`
- [x] 실제 FFmpeg 1인칭·3인칭 멀티캠 Studio 프로젝트 렌더 실측
  - 1280×720·30fps, 1인칭 캠 영상 트랙 + 3인칭 캠 오버레이 트랙 + 브리지 하이라이트 마커 2개
  - 실제 FFmpeg H.264 출력을 생성하고 ffprobe로 코덱·해상도·프레임 수·길이를 확인
  - Rust 테스트: `r4_replaymod_first_third_person_multicam_real_ffmpeg`
- [x] headless Chromium 캡처: `/mnt/ssd240/evidence/fullmoon-replay/r4/`
  - 브리지 표시·적용 후·표시 없음 상태, 1600×1000·1280×800, 다크·라이트, 한국어·영어
  - 가로 넘침 0건 및 표시 없음 상태의 추가 UI 0건 확인
- [x] R4 게이트 문서·해시: `/mnt/ssd240/evidence/fullmoon-replay/r4/R4_GATE.md`, `SHA256SUMS`

## R5 완료 범위

- [x] 대용량 `.mcpr` 탐색/편집 성능과 캐시 전략
  - 정규화 경로 키 요약 캐시(크기·수정 시각·백업 유무 검증, 상한 1024개)로 반복 `replaymod_list`를 `stat` 수준으로 단축
  - 편집·복구 성공 시 `invalidate_summary_cache` 즉시 무효화
  - 리라이트는 raw copy 스트리밍으로 메모리 상한 유지, `FULLMOON_R5_LARGE_MB` 크기 지정 실측 테스트
  - 512MB 실측: cold 탐색 1.13ms·warm 0.15ms·inspect 0.69ms·백업 편집 2,549.7ms·복구 1,324.4ms, RSS 증가 0.3MB, 복구 SHA-256 원본 일치
- [x] ReplayMod 1.16–1.21.x 호환 매트릭스
  - 1.16.5·1.17.1·1.18.2·1.19.4·1.20.1·1.20.4·1.21.1 합성 픽스처 + 커밋된 1.21.4 실제 픽스처
  - 구형 `thumb` 매직 헤더 처리, 원본 엔트리 raw copy 보존, 알 수 없는 메타·마커·보조 타임라인 키 보존
  - 실측 매트릭스 8개 버전 `allPassed: true`, 복구 시나리오 12개 `allContained: true`
- [x] 복구·동시성·플랫폼 경로
  - 손상/잘림/비ZIP/기록·메타 누락/잘못된 JSON: 편집 거부·원본 불변·`.bak`/`.part` 미생성
  - 읽기 전용 디렉터리(`PermissionDenied`)와 읽기 전용 파일 속성(Unix 원자적 교체 / Windows 거부·재시도 정책)
  - 디스크 부족 실패 sink: 쓰기 실패·임시 파일 제거·원본·백업 유지
  - 동시 편집 4건: `EDIT_LOCK` 직렬화, 최초 `.bak` 원본 일치, 복구 100% 일치
  - Unix 열린 읽기 핸들: 이전 inode 원본 유지 + 새 ZIP 검증, Windows `MoveFileExW` 재시도 단위 테스트
  - 손상된 `.bak` 거부·현재 파일 불변, `.bak` 없음 오류
- [x] 접근성·카피 감수
  - 키보드: 목록 카드, 타임바(Arrow/Home/End), 점프(Enter), 구간 창(Tab 트랩·Escape·포커스 복귀), 프리셋
  - 스크린리더: 구간 창 `aria-labelledby`/`aria-describedby`, 타임바 설명, 시간 읽기 `aria-live`, 점프 `.sr-only` `role="status"`
  - headless Chromium 실측 대비(WCAG AA)·키보드·AX 트리·리듀스드 모션, 400개 대형 라이브러리 응답성
  - UI 28/28 checks PASS, 대비 5개 컨텍스트 위반 0건(최소 5.05:1), 400카드 스크롤 60.4fps(평균 16.54ms, 33ms 초과 0프레임)
  - ko/en 리플레이 키 1:1 및 플레이스홀더 일치 계약, 렌더 구현 용어 0건
- [x] 별도 통합 승인 절차·릴리즈 노트 초안
  - [`docs/REPLAY_R5_APPROVAL.md`](docs/REPLAY_R5_APPROVAL.md): 12/31 릴리즈와 분리된 승인 체크리스트·플랫폼 실측 상태·롤백
  - [`docs/REPLAY_RELEASE_NOTES.md`](docs/REPLAY_RELEASE_NOTES.md): 미배포 초안
- [x] R5 게이트·증거: `/mnt/ssd240/evidence/fullmoon-replay/r5/` (`R5_GATE.md`, `SHA256SUMS`, `performance.json`, `compatibility-matrix.json`, `recovery-scenarios.json`, `r5-ui-audit.json`, 스크린샷, 명령 로그)
- [ ] Windows·macOS 실기 스모크 — 별도 승인 후 해당 머신에서 수행 (코드 경로·공용 단위 테스트는 완료)

## R6 안정화 완료 범위

- [x] faststart MP4 절단 시 `moov` 메타데이터만으로 통과하던 실결함 수정
  - ReplayMod 영상 → Studio 미디어 빈 인계에서 `ffprobe -count_packets`로 선언 프레임 수 대비 실제 읽힌 패킷 수 검증
  - 패킷 수만으로 확인할 수 없는 절단은 FFmpeg `partial file` 오류도 거부 신호로 사용
  - 한글/유니코드 경로에서 정상 MP4는 유지하고 절단 MP4는 `Unreadable`로 거부하는 회귀 테스트
  - fix-first: 패치 전 회귀 테스트 실패, 패치 후 통과
- [x] R5 복구·취소 경로 회귀 확인
  - 손상/절단 `.mcpr` 복구를 포함한 replaymod 테스트 23개 전체 통과
  - MP4 가져오기 배치 테스트와 내보내기 취소 시 임시 파일 잔여 정리 테스트 통과
- [x] 검증: `cargo test`(replaymod 23개, import/cancel 2개), `npm test` 297개, `npx tsc --noEmit`, `npm run build`
- [x] R6 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (`R6_GATE.md`, `pre-fix-fail.log`, `post-fix-pass.log`, `r6-artifacts/truncation-sweep.json`, `SHA256SUMS`)

## R7 안정화 완료 범위

- [x] ReplayMod 영상 인계 후 Studio가 생성하는 480p/720p 프록시 트랜스코드의 임시 파일 잔여 실결함 수정
  - `proxy_for`가 생성한 숨김 임시 MP4를 `TempOutputGuard`로 추적하고, 취소(future drop)·타임아웃·FFmpeg 실패·원자적 교체 실패 시 동기 `Drop`으로 정리
  - 정상 완료 시 원자적 교체 후 guard를 해제해 캐시 파일만 게시
  - 실제 FFmpeg로 만든 4K 60fps 한글 경로 MP4의 진행 중 트랜스코드를 취소해 부분 임시 MP4가 남지 않고 캐시가 게시되지 않음을 확인
  - 같은 테스트에서 정상 1280×720 한글 경로 MP4의 480p 프록시를 생성하고 실제 `ffprobe`로 H.264 854×480·AAC·1.216초를 검증한 뒤 재요청 캐시 적중 확인
  - fix-first: 패치 전 누수 실패(exit 101), 패치 후 동일 테스트 통과
- [x] 기존 회귀 확인: replaymod 23개, 프록시 취소·정상 1개, 내보내기 취소 1개, 미디어 가져오기 배치 1개
- [x] 검증: `npm test` 297개, `npx tsc --noEmit`, `npm run build`
- [x] R7 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (`R7_GATE.md`, `R7_pre-fix-fail.log`, `R7_post-fix-pass.log`, `r7-artifacts/`, `R7_SHA256SUMS`)

## R8 안정화 완료 범위

- [x] 다중 리플레이 동시 Studio 인계 시 미디어 레지스트리 유실(lost update) 실결함 수정
  - `import_media_in`의 `media.json` 읽기-병합-쓰기 구간을 `media_registry_lock` 비동기 뮤텍스로 직렬화
  - FFmpeg/ffprobe 검증은 락 밖에서 병렬 수행해 대기 시간을 늘리지 않고 경합만 제거
  - 한글 경로 ReplayMod 영상 2개를 `send_to_studio_in`으로 동시 인계: 패치 전 레지스트리 1개(1건 유실, exit 101), 패치 후 2개 모두 유지(exit 0)
  - 실제 FFmpeg 생성·ffprobe 검증 및 R4 멀티캠·R7 프록시·렌더 취소·배치 가져오기 회귀 통과
- [x] 검증: replaymod 24개, Studio 회귀 4개, `npm test` 297개, `npx tsc --noEmit`, `npm run build`
- [x] R8 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (`R8_GATE.md`, `R8_pre-fix-fail.log`, `R8_post-fix-pass.log`, `r8-artifacts/`, `R8_SHA256SUMS`)

## R9 안정화 완료 범위

- [x] Studio drawtext `fontfile` 경로의 FFmpeg 필터그래프·옵션 2단계 이스케이핑 실결함 수정
  - 한글·공백·어포스트로피·콜론·쉼표·대괄호·세미콜론·퍼센트·백슬래시가 포함된 유효 폰트 경로가 필터그래프 파싱 실패(exit 234)로 렌더되지 않던 문제
  - 옵션 레벨(`\`, `:`, `'`)과 그래프 레벨(작은따옴표 경계)을 함께 이스케이프하고, POSIX 백슬래시를 경로 구분자로 치환하던 동작 제거(Windows에서만 `/` 정규화)
  - 실제 FFmpeg 7.1.5 drawtext 렌더 + 실제 `ffprobe`(H.264 320×180) + 동일 폰트 안전 경로 대비 픽셀 일치 + DejaVu Sans 대비 픽셀 차이로 실제 폰트 로딩 확인
  - fix-first: 패치 전 FFmpeg exit 234(필터그래프 파싱 실패), 패치 후 exit 0
- [x] 검증: replaymod 24개, Studio drawtext/캡션·R4 멀티캠·R7 프록시·렌더 취소 회귀, `npm test` 297개, `npx tsc --noEmit`, `npm run build`
- [x] R9 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (`R9_GATE.md`, `R9_pre-fix-fail.log`, `R9_post-fix-pass.log`, `r9-artifacts/`, `R9_SHA256SUMS`)

## R10 안정화 완료 범위

- [x] `.mcpr` `markers.json`의 개별 마커 항목 필드 누락·손상 복구
  - `realTimestamp`가 없거나 숫자가 아닌 항목, 객체가 아닌 항목이 하나만 있어도 전체 리플레이가 `readable=false`가 되어 탐색·검사·하이라이트·카메라 프리셋·Studio 인계가 모두 막히던 문제
  - 유효한 마커와 카메라 타임라인·썸네일·`recording.tmcpr`은 그대로 복구하고, 손상된 원본 항목은 raw JSON으로 보존해 다음 무손실 편집 때도 사라지지 않음
  - ZIP/JSON 문법 오류·최상위 구조 오류·기록/메타 누락은 기존 R5 계약대로 `readable=false`와 편집 거부 유지
  - 한글·공백 파일명 `.mcpr`에서 복구 → 하이라이트 주입(손상 항목 원문 보존, `.bak` 바이트 일치) → 카메라 프리셋(알 수 없는 타임라인 보존) → 원본 바이트 복원 → Studio 1인칭·3인칭 멀티캠 실제 FFmpeg 렌더 + 실제 `ffprobe`(H.264 640×360, 2.5초, 75프레임)까지 검증
  - fix-first: 패치 전 `readable=false`·`markers.json contains an invalid timestamp`·Studio 인계 마커 0개(exit 101), 패치 후 동일 테스트 통과(exit 0)
- [x] 검증: replaymod 25개, R4 멀티캠·R7 프록시·렌더 취소·Studio 배치 가져오기·R9 폰트 회귀, `npm test` 297개, `npx tsc --noEmit`, `npm run build`
- [x] R10 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (`R10_GATE.md`, `R10_pre-fix-fail.log`, `R10_post-fix-pass.log`, `r10-artifacts/`, `R10_SHA256SUMS`)

## R11 안정화 완료 범위

- [x] Studio FFmpeg 리터럴 이미지 경로 처리 안정화
  - 한글·공백·어포스트로피·대괄호(`[1]`)·`%`·`:;,&=#$!` 등이 포함된 실제 PNG 경로를 FFmpeg `image2`가 파일명 시퀀스 패턴으로 오인해 `ffprobe` 가져오기가 `Unreadable`로 거부되고 프레임 추출·렌더 입력도 열리지 않던 문제
  - PNG/JPEG/WebP/BMP는 확장자별 image-pipe demuxer, GIF는 `gif` demuxer를 명시해 패턴 해석을 차단하고, GIF는 generic `-stream_loop -1`로 클립 길이까지 유지
  - 가져오기(`probe_media_inner`)·프레임 캐시(`frame_for`)·렌더 입력(`input_args`)에 같은 literal demuxer 계약 적용
  - 동일 극단 경로에서 이미지 등록 → 프레임 data URL → 영상 프록시(H.264/AAC) → 이미지+영상 PIP+한글/기호 자막(keyframe opacity·drawtext) → 한글/기호 목적지 MP4 → 실제 `ffprobe`(H.264 640×360, 2초, 60프레임)·전체 디코드 exit 0까지 검증
  - `.mcpr` 경로는 R10/replaymod 회귀, drawtext 폰트 경로 이스케이핑은 R9 회귀, 필터 스크립트·`-passlogfile`·프록시·출력은 argv 경로로 재검증. Studio 멀티트랙 합성은 별도 concat 필터 없이 단일 `filter_complex_script` 그래프로 수행하며, 극단 경로에서 `scale=`·`overlay=`·`drawtext=` 그래프 생성과 렌더가 통과
  - fix-first: 패치 전 같은 테스트 exit 101(이미지 `Unreadable`, `[image2] Could find no file with path ...`), 패치 후 exit 0
- [x] 검증: replaymod 25개, R11 극단 경로, FFmpeg 인자 단위, R4 멀티캠·R7 프록시·렌더 취소·Studio 배치 가져오기·R9 폰트 회귀, `npm test` 297개, `npx tsc --noEmit`, `npm run build`
- [x] R11 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (`R11_GATE.md`, `R11_SUMMARY.md`, `R11_pre-fix-fail.log`, `R11_post-fix-pass.log`, `r11-artifacts/`, `R11_SHA256SUMS`)

## R12 안정화 완료 범위

- [x] ReplayMod 멀티캠·키프레임 타임라인 편집의 잘못된 시간 범위 입력이 Studio FFmpeg 렌더 크래시(`exit 234`)·빈 출력으로 이어지던 결함 수정
  - 멀티캠 3인칭 캠·키프레임 타임라인에서 키프레임 스케일이 모두 100%를 초과(예: 1.2x→2.0x)하면, 렌더 그래프가 소스를 `round_even(canvas × 최소 키프레임 스케일)`로 pre-fit한 뒤 `pad=canvas`를 붙였다. `scale` 출력(예: 768×432)이 캔버스(640×360)보다 커져 FFmpeg `pad`가 `Padded dimensions cannot be smaller than input dimensions`로 실패(`-22`→exit 234)하고 `Nothing was written into output file`로 0바이트 파일만 남겼다.
  - 0초 미만·클립 길이 초과 키프레임 타임스탬프는 `normalize_project`에서 `[0, clip.duration]`으로 클램프·중복 제거되고, 역순 구간(`start >= end`, 즉 `duration ≤ 0`)은 최소 길이 0.05초로 정규화되는데, 이 값이 위 all-zoom-in 키프레임 형태(예: 0초·0.05초에 1.2x→2.0x)를 그대로 만들어 실제 렌더가 실패했다.
  - `RenderGraph::build_media_layer`의 키프레임 스케일 pre-fit을 `prefit_scale = min(최소 키프레임 스케일, 1.0)`으로 고정해 pre-fit 박스가 캔버스를 넘지 않게 하고, `zoompan` z를 `scale / prefit_scale`(항상 ≥ 1)로 계산하도록 수정했다. 100% 이하 스케일 클립의 기존 pre-fit/zoom 동작은 그대로 유지된다.
  - 회귀: 멀티캠(1인칭 캠 + 3인칭 캠 overlay) 프로젝트에 키프레임 타임스탬프 `-1.5s`/`99s`, 역순 구간(`start 2.0s`, `duration -3.0s`→0.05s)과 `-10s`/`100s` 키프레임, 역순 구간 자막을 넣어 실제 `render_core`로 렌더 → `ffprobe` H.264 640×360·30fps·75프레임·2.5초·AAC 48kHz stereo, 전체 디코드 exit 0, 필터그래프 `scale=w=640:h=360`+`zoompan=z='...'/1.000000` 확인
  - fix-first: 패치 전 같은 테스트 exit 101(FFmpeg exit 234, `Padded dimensions cannot be smaller than input dimensions`, 0바이트 출력·빈 파일), 패치 후 exit 0
- [x] 검증: replaymod 26개, R12 키프레임/멀티캠 2개, R11 극단 경로, FFmpeg 인자 단위, 그래프·키프레임·중복 키프레임·색 프리셋 단위, R4 멀티캠·R7 프록시·렌더 취소·Studio 배치 가져오기·R9 폰트 회귀, `npm test` 297개, `npx tsc --noEmit`, `npm run build`
- [x] R12 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (`R12_GATE.md`, `R12_SUMMARY.md`, `R12_pre-fix-fail.log`, `R12_post-fix-pass.log`, `r12-artifacts/`, `R12_SHA256SUMS`)

## R13 안정화 완료 범위

- [x] ReplayMod/Studio 타임라인에서 미디어 클립을 원본보다 길게 늘린 뒤 내보내면 클립 후반부에서 영상 레이어가 사라지고 캔버스 배경이 나오던 프리뷰/내보내기 불일치 수정
  - Studio 프리뷰는 `baseDuration() = sourceSpan / speed` 이후 클립 아웃포인트까지 마지막 프레임을 유지한다. 하지만 프런트엔드 `updateClip(duration)`/`trimClip`은 `sourceSpan/speed`를 넘는 길이를 `freeze`로 저장하고, `normalizeProject`가 `freeze`를 10초로 클램프하면서 `duration`은 그대로 둔다.
  - `RenderGraph::build_media_layer`는 `tpad`를 `clip.freeze`(최대 10초)만큼만 붙여, 2초 원본·15초 클립에서 2+10=12초에 영상 레이어가 EOF(`eof_action=pass`)로 끝나 12~15초가 `0x070B1A` 캔버스 배경으로 내보내졌다.
  - `tpad` 길이를 실제 타임라인 잔여분 `max(0, clip_duration - source_span / speed)`으로 계산하도록 수정해 프리뷰와 동일하게 클립 끝까지 마지막 프레임을 유지한다. 정상 프로젝트(`duration = base + freeze`)의 기존 동작은 동일하다.
  - 회귀: 2초 빨간 원본을 15초로 늘린(정규화 freeze 10초) 클립을 실제 `render_core`로 640×360·15fps·15초 렌더 → `ffprobe` H.264 640×360·15fps·15.000초, 전체 디코드 exit 0, 0.5/11.5/12.5/14.5초 픽셀 모두 `[252,0,0]`, 필터그래프 `tpad=stop_mode=clone:stop_duration=13.0000` 확인
  - fix-first: 패치 전 같은 테스트 exit 101(12.5·14.5초 픽셀 `[6,10,25]` 캔버스 배경, `tpad...10.0000`), 패치 후 exit 0
- [x] 검증: replaymod 26개, R13 확장 클립 2개, R12 키프레임/멀티캠 2개, R4 멀티캠·R7 프록시·렌더 취소·Studio 배치 가져오기·R9 폰트·R11 극단 경로 회귀, FFmpeg 인자·그래프·키프레임·중복 키프레임·색 프리셋·자막 줄바꿈·오디오 계약 단위, `npm test` 298개, `npx tsc --noEmit`, `npm run build`
- [x] R13 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (`R13_GATE.md`, `R13_SUMMARY.md`, `R13_pre-fix-fail.log`, `R13_post-fix-pass.log`, `r13-artifacts/`, `R13_SHA256SUMS`)

## R14 안정화 완료 범위

- [x] Studio 자동 크로스페이드가 2초를 넘는 겹침에서 프리뷰와 내보내기의 페이드 길이가 달라지던 불일치 수정
  - 프런트엔드 `normalizeProject()`는 클립 `crossfade`를 모두 0으로 초기화한 뒤 인접 겹침에서 `min(overlap, a.duration, b.duration, 2)`로 자동 크로스페이드를 계산한다. 실제로 두 6초 클립을 4초 겹치게 놓으면 프리뷰는 2초 페이드(`blue` 알파 3초 0.5·5초 1.0)를 쓴다.
  - 내보내기 `render_core()`는 요청 프로젝트를 Rust `normalize_project()`로 다시 정규화하는데, 이 함수는 `crossfade`를 `0..5`로 클램프만 하고 겹침에서 `.min(5.0)`으로 다시 계산했다. 그 결과 같은 프로젝트가 프리뷰 2초·내보내기 4초 페이드로 렌더돼, 타임라인 미리보기와 최종 출력이 서로 다른 전환이 나왔다.
  - `normalize_project()`가 프리뷰와 동일하게 모든 클립 `crossfade`를 0으로 초기화한 뒤 겹침 자동 크로스페이드를 `AUTO_CROSSFADE_MAX_SEC = 2.0`으로 제한하도록 수정했고, `auto_crossfade`가 꺼진 프로젝트에서는 후행 클립의 잔여 `crossfade`도 남지 않는다. 프런트엔드 `normalizeProject()`와 인스펙터의 2초 전환 상한을 단일 계약으로 맞췄다.
  - 회귀: 두 6초 클립을 4초 겹치게 한 프로젝트를 실제 `render_core()`로 640×360·15fps·8초 렌더 → `ffprobe` H.264 640×360·15fps·120프레임·yuv420p·8.000초·오디오 존재, 전체 디코드 exit 0. 필터그래프 `fade=t=out:st=4.0000:d=2.0000`·`fade=t=in:st=2.0000:d=2.0000` 확인, 픽셀 1.0초 `[252,0,0]`·3.0초 `[127,0,126]`(프리뷰 50/50 기대 `[126,0,126]`)·5.0초 `[0,0,252]`·7.0초 `[0,0,252]`
  - fix-first: 패치 전 같은 테스트 exit 101(내보내기 정규화 `crossfade=4.0`, 필터그래프 `d=4.0000`, 3.0초 픽셀 `[141,0,69]`·5.0초 `[15,0,194]`), 패치 후 exit 0. 프런트엔드 계약 테스트도 패치 전 exit 1, 패치 후 exit 0
- [x] 검증: replaymod 26개, R14 자동 크로스페이드 2개, R13 확장 클립 2개, R12 키프레임/멀티캠 2개, R11 극단 경로·R4 멀티캠·R7 프록시·렌더 취소·Studio 배치 가져오기·R9 폰트 회귀, FFmpeg 인자·그래프·키프레임·중복 키프레임·색 프리셋·자막 줄바꿈·오디오 계약 단위, `npm test` 299개, `npx tsc --noEmit`, `npm run build`
- [x] R14 증거: `/mnt/ssd240/evidence/fullmoon-replay/` (`R14_GATE.md`, `R14_SUMMARY.md`, `R14_pre-fix-fail.log`, `R14_post-fix-pass.log`, `R14_ts-contract-pre-fix-fail.log`, `R14_ts-contract-post-fix-pass.log`, `r14-artifacts/`, `R14_SHA256SUMS`)

## R15 안정화 완료 범위

- [x] Studio 16:9 타임라인에서 배경 블러가 프리뷰에만 빠지고 내보내기에는 적용되던 불일치 수정
  - 인스펙터의 배경 블러 토글과 라이브러리 원클릭 효과는 프로젝트 비율과 무관하게 `clip.backgroundBlur`를 켜고, 타임라인 `BLUR` 배지와 Rust `RenderGraph::build_media_layer` 내보내기도 비율과 무관하게 1.16× cover + `boxblur` 배경 레이어를 렌더한다. `StudioPreview`는 `shorts && clip.backgroundBlur` 조건 때문에 9:16에서만 `.studio-layer-bg`를 마운트해, 16:9 프로젝트(또는 9:16에서 16:9로 되돌린 프로젝트)의 미리보기와 최종 출력이 서로 달랐다.
  - 배경 레이어의 `shorts` 게이트를 제거하고 `PreviewMedia` 메모 비교·비디오 동기화 의존성에서 불필요한 `shorts`를 제거해, `backgroundBlur=true`인 media/image 클립은 모든 비율에서 export와 같은 배경 레이어(`0.82 × transitionAlpha`, CSS blur)를 마운트하고 배경 `<video>`도 같은 seek/rate/transport sync를 받는다.
  - fix-first: 실제 `StudioPreview` 컴포넌트를 SSR 렌더한 계약 테스트가 패치 전 16:9(`aspect=16:9`, `backgroundBlur=true`)에서 `.studio-layer-bg` 누락으로 exit 1, 패치 후 같은 테스트 exit 0. 같은 시나리오의 실제 640×360·15fps 16:9 FFmpeg 렌더는 패치 전후 모두 `scale=742:418:force_original_aspect_ratio=increase,crop=640:360,boxblur=8:2,eq=saturation=1.15,format=rgba,colorchannelmixer=aa=0.8200`과 corner pixel `[211,1,4]`(blur on) / `[6,10,25]`(blur off control)를 보여, 패치 전에는 내보내기만 배경을 칠하던 불일치가 패치 후 프리뷰 마운트와 일치함을 확인했다. 9:16 blur와 blur-off 제어군, foreground center `[253,0,0]`, ffprobe 640×360 H.264 2.000초, 전체 디코드 exit 0도 함께 검증했다.
- [x] 검증: replaymod 26개, R15 16:9 background blur export 1개, R14 자동 크로스페이드 2개, R13 확장 클립 2개, R12 키프레임/멀티캠 2개, R11 극단 경로·R4 멀티캠·R7 프록시·렌더 취소·Studio 배치 가져오기·R9 폰트 회귀, background blur plan 1개, FFmpeg 인자·그래프·키프레임·중복 키프레임·색 프리셋·자막 줄바꿈·오디오 계약 단위, `npm test` 300개, `npx tsc --noEmit`, `npm run build`
- [x] R15 증거: `/mnt/ssd240/evidence/fullmoon-replay/` (`R15_GATE.md`, `R15_SUMMARY.md`, `R15_ts-contract-pre-fix-fail.log`, `R15_ts-contract-post-fix-pass.log`, `R15_pre-fix-export.log`, `R15_post-fix-pass.log`, `R15_ts-blur-contract.log`, `r15-artifacts/`, `R15_SHA256SUMS`)

## R16 안정화 완료 범위

- [x] 원본 복원에서 손상 백업을 정상 리플레이에 먼저 덮어쓰던 데이터 손실 결함 1건 수정
  - 기존 `restore_camera_in()`은 임시 백업의 ZIP 구조와 `recording.tmcpr` 존재만 확인한 뒤 `atomic::replace_prepared()`로 교체하고, 교체 후에야 `snapshot_recording_sync()`로 메타데이터·마커·카메라 정보를 읽었다. ZIP 구조가 정상이지만 이 정보가 손상된 백업이면 복원 오류를 반환하면서 현재 정상 `.mcpr`까지 손상 상태로 바뀌었다.
  - 임시 파일을 같은 `snapshot_recording_sync()`로 **교체 전에** 읽어 검증하고, 검증에서 얻은 카메라 수를 성공 응답에 재사용한다. 파싱 실패 시 임시 파일만 지우고 현재 파일과 백업은 바이트 그대로 보존한다. 원자적 교체 이후 실패할 수 있던 중복 파싱은 제거했다. UI·IPC 계약이나 사용자 문구는 바꾸지 않아 내부 형식·파서 오류가 새로 노출되지 않는다.
  - 회귀: 한글·공백 경로에서 실제 카메라 프리셋을 적용한 후, ZIP 안전 검사를 통과하지만 읽기는 실패하는 백업 6종(메타데이터 누락·JSON 절단·배열형 메타데이터·잘못된 재생 길이·절단 마커 JSON·배열형 카메라 정보)을 각각 복원한다. 오류 반환, 현재 파일·백업 불변, 후속 `inspect_in()` 성공, 임시 파일 없음, 정상 백업으로 재시도 시 최초 원본 바이트/SHA-256 일치 및 카메라 수 3을 모두 검증한다.
  - fix-first: 동일 테스트가 패치 전 exit 101이며 6종 모두 `currentPreserved=false`, `readableAfterRejection=false`로 재현된다. 패치 후 exit 0이며 6종 모두 보존·재검사·정상 재시도가 통과한다. 독립 Python 감사가 전/후/전체 테스트 18개 사례의 실제 ZIP CRC·`recording.tmcpr` 바이트·관측 SHA-256과 파일의 일치를 확인한다.
- [x] 필수 검증: `npm test` **300 passed**, `npx --no-install tsc --noEmit` exit 0, `npm run build` exit 0, **필터 없는** `cargo test --offline -j 2` **374 passed / 0 failed / 67 ignored**(기존 실환경·수동 증거 테스트), `git diff --check` exit 0
  - 전체 Rust 테스트에 4종 카메라·마커 주입·최초 백업/원본 SHA-256 왕복·R5 복구·동시 영상 인계·R10 마커 복구/멀티캠·R11–R15 회귀가 포함된다. R4의 실제 1·3인칭 멀티캠은 H.264 1280×720·30fps·2.5초·75프레임, 마커 2개·동시 시작 트랙 2개를 유지한다.
- [x] 증거: `/mnt/ssd240/evidence/fullmoon-replay/` (`R16_GATE.md`, `R16_SUMMARY.md`, `R16_pre-fix-fail.log`, `R16_post-fix-pass.log`, `R16_cargo-test.log`, `R16_binary-audit.json`, `r16-artifacts/`, `R16_SHA256SUMS`)
- [x] `feat/clips-replaymod-studio`에서 기준 `b49cc17` 이후 R16 로컬 커밋 1건. `release/client-1231-rc`는 `d5495a15f93718896fb76d0906112365c840ef1c`로 유지하며 push·병합·Opus 사용 없음.

## R2 공개 계약

R2에서 기존 6개 ReplayMod IPC에 아래 2개를 추가했다.

```text
replaymod_restore_camera
replaymod_reveal
```

- `ReplayMediaItem.hasBackup`으로 복원 버튼 노출 여부를 판단한다.
- `restore_camera_in`은 원본 `.bak`을 검증한 뒤 임시 파일 검증·원자적 교체로 복구한다.
- `reveal_in`은 선택한 리플레이 파일이 있으면 그 파일을, 없으면 자동 탐색 폴더를 연다.

## R1 공개 계약

Tauri IPC(전체 10개):

```text
replaymod_list
replaymod_inspect
replaymod_thumbnail
replaymod_apply_preset
replaymod_inject_highlights
replaymod_send_to_studio
replaymod_restore_camera
replaymod_reveal
replaymod_bridge_status
replaymod_bridge_apply
```

TypeScript `PinionCore`와 `MockCore`도 같은 10개 메서드를 노출한다. `ReplayStudioHandoff`는 렌더 영상용 `mediaBin`과 Studio 타임라인 마커용 `markers`를 함께 반환한다.

## 검증

```bash
cd launcher/src-tauri
CARGO_TARGET_DIR=/mnt/ssd240/build/fullmoon-replay/cargo-target \
  cargo test --offline -j 2 replaymod

cd pinion-mod
./gradlew --offline test
./gradlew --offline build

cd launcher
npm test
npx tsc --noEmit
npm run build
```

- R5 검증 증거: `/mnt/ssd240/evidence/fullmoon-replay/r5/` (R5_GATE, 대용량 성능 실측, 1.16–1.21 호환 매트릭스, 복구 시나리오, UI 접근성·대형 라이브러리 실측, 전체 명령 로그)
- R6 안정화 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (fix-first 실패·통과 로그, 한글 경로 MP4 ffprobe/ffmpeg 실측, 전체 게이트 로그, SHA256SUMS)
- R7 안정화 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (프록시 취소 fix-first 실패·통과 로그, 한글 경로 MP4 FFmpeg/ffprobe 실측, 전체 게이트 로그, R7_SHA256SUMS)
- R8 안정화 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (동시 리플레이 인계 레지스트리 경합 fix-first 실패·통과 로그, 한글 경로 MP4 FFmpeg/ffprobe 실측, 전체 게이트 로그, R8_SHA256SUMS)
- R9 안정화 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (drawtext 폰트 경로 이스케이핑 fix-first 실패·통과 로그, 실제 FFmpeg drawtext 렌더·ffprobe·픽셀 대조 실측, 전체 게이트 로그, R9_SHA256SUMS)
- R10 안정화 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (개별 마커 항목 복구 fix-first 실패·통과 로그, 한글·공백 `.mcpr` 무손실 편집·복원, Studio 멀티캠 실제 FFmpeg 렌더·ffprobe 실측, 전체 게이트 로그, R10_SHA256SUMS)
- R11 안정화 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (Studio 이미지 `image2` 패턴 오인식 fix-first 실패·통과 로그, 극단 경로 프레임·프록시·자막·출력 실제 FFmpeg/ffprobe·전체 디코드 실측, 전체 게이트 로그, R11_SHA256SUMS)
- R12 안정화 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (멀티캠/키프레임 범위·zoompan pre-fit fix-first 실패·통과 로그, 실제 멀티캠 FFmpeg 렌더·ffprobe·전체 디코드 실측, 전체 게이트 로그, R12_SHA256SUMS)
- R13 안정화 증거: `/mnt/ssd120/evidence/fullmoon-replay/` (확장 클립 freeze/tpad fix-first 실패·통과 로그, 실제 FFmpeg 렌더·ffprobe·픽셀·전체 디코드 실측, 전체 게이트 로그, R13_SHA256SUMS)
- R14 안정화 증거: `/mnt/ssd240/evidence/fullmoon-replay/` (자동 크로스페이드 2초 상한 fix-first 실패·통과 로그, 실제 FFmpeg 렌더·ffprobe·필터그래프·픽셀·전체 디코드 실측, 전체 게이트 로그, R14_SHA256SUMS)
- R15 안정화 증거: `/mnt/ssd240/evidence/fullmoon-replay/` (16:9 배경 블러 프리뷰 누락 fix-first 실패·통과 로그, 실제 StudioPreview 렌더·FFmpeg 렌더·ffprobe·필터그래프·픽셀·전체 디코드 실측, 전체 게이트 로그, R15_SHA256SUMS)
- R16 안정화 증거: `/mnt/ssd240/evidence/fullmoon-replay/` (손상 백업 사전 검증 fix-first 실패·통과, 6종 백업 거부·원본/백업 바이트·SHA-256 보존·정상 복원 재시도, 독립 ZIP/바이트 감사, 필터 없는 전체 Rust 테스트·프런트엔드 게이트 로그, R16_SHA256SUMS)
- R4 통합 검증 증거: `/mnt/ssd240/evidence/fullmoon-replay/r4/` (R4_GATE, 브리지 UI 캡처, `.mcpr` SHA-256 왕복 실측, 멀티캠 FFmpeg 렌더·ffprobe, 전체 명령 로그)
- R3 브리지 검증 증거: `/mnt/ssd240/evidence/fullmoon-replay/r3/` (Java 테스트·모드 빌드, Rust replaymod 테스트, TS 계약, 의존성 스캔)
- R2 스크린샷·브라우저 검증 증거: `/mnt/ssd240/evidence/fullmoon-replay/r2-ui/`
  - 포함: 1600×1000·1280×800 다크/라이트, 프리셋 적용, 구간 팝오버/적용, 영어, 클립 진입, 영상/녹화 Studio 인계, 명령 로그, 실측 JSON
- 테스트 증거: `/mnt/ssd240/evidence/fullmoon-replay/`
- 빌드 타깃: `/mnt/ssd240/build/fullmoon-replay/cargo-target`
- 픽스처 검증: `unzip -t launcher/src-tauri/tests/fixtures/replaymod-valid.mcpr`

## R1 이후 제약

- R1은 `.mcpr` 패킷 스트림을 해석하지 않으므로 플레이어 추적 카메라는 후속 과제다.
- `.mcpr` 자체는 Studio가 직접 재생할 수 있는 미디어가 아니다. `.mp4`는 즉시 미디어 빈으로 가져오고, 녹화 리플레이는 마커·카메라·멀티캠 트랙 계약을 Studio에 전달한다.
- R2는 리플레이 탐색·하이라이트 이동·카메라 프리셋·Studio 인계까지 완료했다.
- R3은 인게임 Fabric 모드의 선택적 ReplayMod 브리지까지 완료했다. ReplayMod 미설치 환경에서는 `isModLoaded` 게이트에서 즉시 반환하는 단일 검사 외에 아무 부작용이 없다.
- R4는 브리지 UI 연결, 무손실 왕복 실측, 1인칭·3인칭 멀티캠 Studio 실제 FFmpeg 렌더 검증까지 완료했다.
- R5는 대용량 캐시·버전 호환·복구 시나리오·접근성·별도 승인 절차까지 완료했다. `.mcpr` 패킷을 직접 디코딩해 영상으로 만드는 기능은 별도 범위다. Windows·macOS 실기 스모크는 별도 승인 후 수행한다.
- 12/31 릴리즈 브랜치로의 이식/병합은 별도 승인 없이 수행하지 않는다.
