# Fullmoon Replay Studio — ReplayMod (.mcpr) / 클립 스튜디오 연동 설계

- 상태: **R1–R5 구현·검증 완료**, 별도 릴리즈 승인 대기 (초안: [`REPLAY_R5_APPROVAL.md`](REPLAY_R5_APPROVAL.md))
- 작업 레인: `/mnt/ssd240/lane-fullmoon-replay` · `feat/clips-replaymod-studio`
- 릴리즈 격리: 이 문서와 구현은 **12/31 릴리즈(`release/client-1231-rc`)와 완전 별개**다. 메인 저장소, Oracle, 타 레인은 수정하지 않는다.
- 목표: Minecraft ReplayMod 리플레이를 PUBG 리플레이처럼 직관적으로 탐색·카메라 연출·클립화하고, Fullmoon Clip Studio의 미디어 빈과 타임라인 마커로 원클릭 전달한다.

## 1. UX 원칙

사용자는 파일 형식, 내부 컨테이너, JSON 키, 키프레임 수식, 좌표 계산을 알 필요가 없다.

1. **리플레이를 연다** — 자동 탐색된 리플레이와 렌더 영상이 카드로 보인다.
2. **하이라이트를 누른다** — 킬·클러치·보스 같은 사건 칩을 누르면 해당 장면으로 즉시 이동한다.
3. **카메라를 한 번에 고른다** — 다음 네 가지 프리셋 카드만 보여준다.
   - **3인칭 궤도** (`orbit`)
   - **팔로우** (`follow`)
   - **시네마틱 팬** (`cinematic-pan`)
   - **슬로우 줌** (`dramatic-zoom`)
4. **클립 스튜디오로 보낸다** — 한 번의 버튼으로 미디어 빈과 하이라이트 마커를 Studio에 전달한다.

UI 문구에는 `.mcpr`, `.tmcpr`, `JSON`, `markers.json`, `timelines.json`, `keyframe`, `quaternion` 같은 구현 용어를 노출하지 않는다. 오류도 안정적인 사용자 문장으로 매핑하고, 원본 파일 경로·ZIP 내부 구조·파서 예외는 네이티브 로그에만 남긴다.

## 2. R1–R5 마일스톤

### R1 — 안전한 로컬 기반 + 무손실 편집 코어 (이번 구현)

범위:

- `replay_recordings/*.mcpr`와 `replay_videos/*.mp4` 자동 탐색
  - 데이터 루트 바로 아래 폴더와 `instances/*/minecraft/replay_*` 폴더를 함께 스캔한다.
  - 경로를 키로 쓰지 않고 정규화 경로 해시 기반의 안정적인 `id`로 UI와 IPC를 연결한다.
- 안전한 ZIP 파싱
  - 모든 엔트리의 경로 탈출(`..`, 절대 경로, 드라이브 문자, 백슬래시), 중복 이름, 심볼릭 링크를 거부한다.
  - 엔트리 수·전체 선언 크기·엔트리 크기 상한, 실제 읽기 상한(`limit + 1`), 압축률 상한으로 ZIP bomb을 방어한다.
  - 허용 목록 엔트리만 읽는다: `metaData.json`, `markers.json`, `timelines.json`, `thumb.jpg`/`thumb.png`/legacy `thumb`, `recording.tmcpr` 존재 확인.
- 메타데이터·마커·카메라 경로·썸네일 읽기
  - 썸네일은 4 MiB 이하만 읽어 `data:image/...;base64,...`로 반환한다.
  - 레거시 `thumb`의 7바이트 ReplayMod 매직 헤더를 안전하게 벗긴다.
- Fullmoon 하이라이트 → ReplayMod 마커 주입
  - 입력은 기존 클립 이벤트와 같은 `{ kind, offsetS }` 형태이며, 클립이 리플레이 안에서 시작하는 위치 `clipOffsetMs`를 더해 배치한다.
  - 기존 마커 배열과 미지의 필드를 의미적으로 보존하고, 같은 시각·이름의 Fullmoon 마커는 중복 주입하지 않는다.
  - 마커 위치가 없으면 기존 카메라 경로의 가장 가까운 위치, 기존 마커 위치, 기본 안전 좌표 순으로 보완한다.
- 원클릭 카메라 프리셋 → ReplayMod 메인 타임라인 생성
  - ReplayMod가 실제로 읽는 `timelines.json`의 `""` 키(메인 타임라인)에 시간 경로 + 카메라 경로 두 개를 생성한다.
  - 시간 경로: `timestamp` 속성, 선형 보간.
  - 카메라 경로: `camera:position`, `camera:rotation`, 큐빅 스플라인 보간.
  - 다른 타임라인 키는 보존한다.
  - 선택 구간이 전체가 아니면 앞뒤에 고정 키를 추가해 전체 리플레이에서 안전하게 재생되도록 한다.
- 무손실 저장
  - 첫 편집 전 원본을 `<파일명>.mcpr.bak`으로 한 번만 백업한다. 이후 편집은 최초 원본 백업을 덮어쓰지 않는다.
  - 원본 ZIP의 변경하지 않는 엔트리는 **raw copy**하여 압축 바이트와 CRC를 그대로 유지한다. 특히 `recording.tmcpr`는 압축 해제·재압축하지 않는다.
  - 임시 파일에 새 ZIP을 쓰고, `recording.tmcpr`의 CRC/압축 크기/원본 크기와 교체 대상 엔트리의 왕복 내용을 검증한 뒤 같은 디렉터리의 원자적 교체를 수행한다.
  - 실패 시 원본과 `.bak`을 유지하고 임시 `.part` 파일을 제거한다.
- Tauri IPC / TypeScript 계약
  - `replaymod_list`
  - `replaymod_inspect`
  - `replaymod_thumbnail`
  - `replaymod_apply_preset`
  - `replaymod_inject_highlights`
  - `replaymod_send_to_studio`
  - `PinionCore`, `TauriCore`, `MockCore`에 동일 계약을 추가한다.
  - R2에서 `replaymod_restore_camera`, `replaymod_reveal`을 추가해 전체 8개 계약이 된다.
- Studio 연동 계약
  - `ReplayStudioHandoff { item, mediaBin, markers }`
  - 렌더된 `.mp4`는 기존 Studio 미디어 가져오기 경로를 통해 미디어 빈에 등록한다.
  - `.mcpr`의 마커는 `StudioMarker`(`id`, `time`, `label`, `kind`)로 변환한다. `Fullmoon · kill` 형태의 이름은 Studio 마커 `kind = "kill"`로 복원한다.
  - R1에서는 `.mcpr` 자체를 재생 가능한 미디어로 꾸며내지 않는다. R4는 준비된 1인칭·3인칭 영상 자산의 멀티캠 렌더 경로를 실측했고, `.mcpr` 패킷 디코딩 영상화는 후속 과제다.

R1 완료 기준:

- 실제 유효 `.mcpr` ZIP 픽스처로 탐색·메타·마커·타임라인·썸네일 왕복 테스트 통과
- 4개 프리셋 모두 유효한 ReplayMod 타임라인 구조 생성
- 마커 주입 후 `recording.tmcpr`와 원본 `.bak`의 무손실성 검증
- 경로 탈출 및 ZIP bomb 거부 테스트
- `cargo test --offline -j 2 replaymod`, `npm test`, `npx tsc --noEmit` 통과
- 증거 저장: `/mnt/ssd240/evidence/fullmoon-replay/`

### R2 — ReplayMod 라이브러리 화면 (원클릭 UX, 완료)

범위:

- 사이드바/클립 스튜디오 영역에 **리플레이** 화면 추가. 카드에는 이름, 길이, 서버/버전 대신 사용자 친화적 설명, 썸네일, 하이라이트 개수만 표시한다.
- 카드 클릭 시:
  - 하이라이트 타임라인과 점프 칩 표시
  - 네 가지 카메라 프리셋 카드 표시
  - "Fullmoon Clip Studio로 보내기" 주 버튼 표시
- 프리셋 적용은 1클릭(확인 모달 없음)으로 수행하고, `.bak`이 있으면 "원래 카메라로 되돌리기"를 제공한다.
- 렌더된 영상 카드는 미디어 빈과 첫 비디오 트랙에 바로 담고, 녹화 리플레이는 하이라이트 마커와 함께 Studio 프로젝트를 열어 1인칭·3인칭 멀티캠 정렬 단계까지 이어 준다(실제 멀티캠 렌더 경로는 R4에서 실측).
- 파일 선택 대화상자 없이 자동 탐색 결과를 사용하며, 새로고침 버튼과 폴더 열기만 보조 동작으로 둔다.
- 한국어/영어 i18n 키를 동시에 추가하고, 기술 용어가 노출되지 않는지 계약 테스트로 고정한다.

완료 기준:

- 키보드만으로 카드 선택 → 하이라이트 점프 → 프리셋 → Studio 보내기 가능
- 1600×1000과 1280×800, 다크/라이트에서 가로 넘침·잘림 없음
- 빈 상태·손상된 파일·읽기 전용 파일·백업 존재 상태의 사용자 문구 명확
- 스크린샷/접근성 증거 저장

R2 구현 결과(2026-12-31):

- 레일·클립 헤더·Studio 상단바·커맨드 팔레트에서 리플레이로 진입한다.
- 1600×1000 실측: 좌측 라이브러리 336px, 상세 덱 896px, 미리보기 360px. 레일·상단바·독을 제외한 본문은 908px이며 가로 넘침이 없다.
- 1280×800 실측: 라이브러리 307px, 상세 덱 605px, 미리보기 216px. CTA까지 한 화면에 들어오고 가로 넘침이 없다.
- 카메라 프리셋은 활성 카드, 적용 완료 문구, 원본 복원 버튼으로 상태를 피드백한다.
- Studio는 `document.body` 포털과 전용 z-index로 열어 기존 레일·상단바·독이 편집기 위로 겹치지 않는다.
- 실제/생성 썸네일, 하이라이트 타임바, 점프 칩, 빈/오류/읽기 전용 상태를 제공한다.
- 구간 지정 팝오버로 시작/끝을 고르고, 적용한 프리셋을 그 구간에만 반영한다.
- 녹화 리플레이를 보내면 `1인칭 캠`·`3인칭 캠` 트랙과 하이라이트 마커가 같은 시간축에 정렬된 5트랙 프로젝트가 만들어진다.
- headless Chromium 캡처(1600×1000·1280×800, 다크/라이트)는 `/mnt/ssd240/evidence/fullmoon-replay/r2-ui/`에 보관한다.

### R3 — 선택적 Fabric ReplayMod 브리지 (완료)

목표: 인게임 Fullmoon 모드가 ReplayMod와 **선택적으로만** 얇게 연결되어, 플레이 중 하이라이트 마커와 카메라 프리셋 요청을 로컬 브리지에 기록하고, 런처가 그 기록을 기존 무손실 편집기로 `.mcpr`에 반영한다. ReplayMod가 설치되지 않은 환경에서는 코드·클래스 로딩·파일·스레드·키 바인딩 어느 것도 추가되지 않는다.

Fabric/모드 구조:

- 진입점은 기존 `PinionClient.onInitializeClient()`이며, `PinionKeys.register()` 뒤에 `ReplayBridgeBootstrap.register()`를 한 줄로 호출한다.
- `ReplayBridgeBootstrap`은 `FabricLoader.getInstance().isModLoaded("replaymod")`를 **가장 먼저** 확인한다. 거짓이면 즉시 반환: 키 바인딩 등록 없음, 틱 리스너 없음, 디렉터리 생성 없음, 클래스 탐색 없음.
- ReplayMod가 있을 때만 `ReplayBridgeProbe`가 문자열 클래스 이름(`com.replaymod.replay.ReplayModReplay`, `com.replaymod.replaystudio.data.Marker`)을 `Class.forName(name, false, loader)`로 확인한다. `ClassNotFoundException`·`LinkageError`·`SecurityException`은 모두 "없음"으로 처리하며 예외를 밖으로 던지지 않는다.
- `fabric.mod.json`에는 `depends`가 아니라 `suggests: { "replaymod": "*" }`만 둔다. 어떤 소스 파일도 `import com.replaymod...`를 하지 않는다(계약 테스트로 고정).
- 브리지는 스레드·타이머·열린 핸들을 소유하지 않는다. 비활성 상태의 `recordHighlight`/`requestPreset`은 단일 불리언 검사 후 `false`를 반환한다.

로컬 브리지 파일 계약 (protocol 1):

- 위치: `<instance>/minecraft/pinion/replaymod-bridge/` (자동 탐색의 `root` 및 `root/instances/*/minecraft`와 같은 기준).
- `state.json`: `{ protocol, active, replaymodVersion, modVersion, markerApi, updatedAtMs, lastSeq }`. 임시 파일에 쓴 뒤 원자적 이동으로 교체한다.
- `events.jsonl`: append-only NDJSON. 한 줄 = 한 이벤트, 최대 4 KiB / 최대 2000줄(런처는 최신 4 MiB 꼬리만 읽는다).
  - `{"protocol":1,"seq":1,"type":"bridge_ready","atMs":…,"replaymodVersion":"2.6.11"}`
  - `{"protocol":1,"seq":2,"type":"highlight","atMs":…,"offsetMs":…,"kind":"kill","label":"보스 처치"}`
  - `{"protocol":1,"seq":3,"type":"preset_request","atMs":…,"offsetMs":…,"preset":"follow","startMs":1000,"endMs":11000}`
- `seq`는 세션을 넘어 이어지고, 손상된 줄은 읽을 때 건너뛴다. `kind`는 런처 `sanitize_kind`와 같은 규칙(ASCII `a-z0-9_-`, 40자)으로, `label`은 제어문자 제거·80자로 정규화한다.
- 프리셋 값은 런처와 동일한 4종(`orbit`, `follow`, `cinematic-pan`, `dramatic-zoom`)만 허용한다.

런처 연동 (`replaymod.rs`):

- `bridge_snapshot_in(root)`은 `state.json`과 `events.jsonl`을 크기 제한·심볼릭 링크 거부·꼬리 읽기로 안전하게 해석한다. 다른 protocol(>1)이나 손상된 줄은 `discarded`로 세고 나머지는 계속 읽는다. 브리지 파일이 없으면 `active: false`가 정상 결과다.
- 이벤트 시각 정렬: 모드가 찍은 `atMs`(벽시계)에서 기록의 `metaData.date`를 뺀 값이 리플레이 안 위치(ms)다. 기록에 `date`가 없으면 모드의 `offsetMs`(월드 진입 후 경과)를 사용한다. 기록 구간 밖 이벤트는 무시한다.
- `apply_bridge_in(root, id)`는 창 안의 `highlight`를 기존 `replaymod_inject_highlights` 경로로(중복 멱등), 가장 최근 `preset_request`를 기존 `replaymod_apply_preset` 경로로 적용한다. 두 경로 모두 무손실 ZIP 재작성·`.bak`·`recording.tmcpr` raw copy 불변식을 그대로 따른다. 브리지가 없으면 아무것도 쓰지 않는다.
- IPC 2개 추가: `replaymod_bridge_status`(스냅샷), `replaymod_bridge_apply(id)`(적용 결과). `PinionCore`·`TauriCore`·`MockCore`와 TS 타입 `ReplayBridgeSnapshot`/`ReplayBridgeEvent`/`ReplayBridgeApplyResult`를 같은 모양으로 둔다.
- 공유 픽스처 `launcher/src-tauri/tests/fixtures/replaymod-bridge-events.jsonl`·`replaymod-bridge-state.json`을 Java 테스트와 Rust 테스트가 함께 파싱해 필드 이름·순서·protocol을 대조한다.

무영향 검증 (ReplayMod 미설치):

- Java 단위 테스트: 미설치 게이트에서 probe 호출 0회·디렉터리 미생성·20만 회 `record*` 호출이 단일 불리언 검사로 끝남(수 초 미만)을 확인하고, `NoClassDefFoundError`/런타임 예외/빈 버전 probe가 모두 비활성으로 저하됨을 확인한다. 실제 테스트 클래스패스(ReplayMod 없음)에서 `Class.forName` 기반 probe가 예외 없이 "없음"을 반환하는지도 검증한다.
- Rust 테스트: 브리지 파일이 없는 워크스페이스에서 `active: false`, `apply`가 원본 `.mcpr`와 디렉터리를 그대로 둠을 확인한다.
- 계약 테스트: `import com.replaymod` 0건, `com.replaymod.` 문자열은 probe 파일에만 존재, `fabric.mod.json`의 `depends`에 replaymod 없음, `isModLoaded` 게이트가 브리지 생성·키 바인딩·틱 등록보다 먼저 실행됨을 소스로 고정한다.
- 증거: `/mnt/ssd240/evidence/fullmoon-replay/r3/` (Java/Rust/TS 테스트 로그, 모드 jar 목록, 소스 스캔 결과, 환경 기록).

### R4 — 인게임 브리지 UI 연결·무손실 왕복 실측·멀티캠 렌더 마감 (완료)

목표: R3 브리지 IPC를 사용자 문구로 자연스럽게 연결하고, 실제 픽스처 기반 무손실 왕복과 실제 FFmpeg 멀티캠 렌더를 실측으로 마감한다.

구현 및 검증 결과(2026-12-31):

- Replay UI 연결
  - 선택한 녹화에 `게임 중 표시`가 있을 때만 상단에 `게임 중 표시 불러오기` 원클릭 버튼과 개수 배지를 표시한다.
  - 표시가 없거나 ReplayMod가 없으면 버튼·문구·추가 레이아웃이 생기지 않아 기존 UI가 그대로 유지된다.
  - `replaymod_bridge_status`로 상태를 읽고 `replaymod_bridge_apply`로 하이라이트·최신 카메라·구간을 반영하며, 적용 직후 마커·점프 칩·타임바·프리셋 활성 상태·원래 카메라 복원 버튼·완료 문구를 갱신한다.
  - 한국어·영어 모두 해요체이며 `브리지`, `이벤트`, `IPC`, `JSON`, 키프레임 같은 구현 용어를 노출하지 않는다.
- `.mcpr` 무손실 왕복 실측
  - 실제 ZIP 픽스처 원본 SHA-256 `796479c749c95feb3d731dc2d4d059b69a2a99d5295ce83f3ac5a1a71290a899`
  - 공유 브리지 픽스처의 하이라이트 2개와 `follow` 카메라·구간을 주입한 수정본 SHA-256이 원본과 다름을 확인했다.
  - `.bak`은 원본 바이트와 SHA-256 100% 일치하고, `restore_camera_in` 복구 후 레코딩 파일도 원본 바이트·SHA-256 100% 일치한다.
  - Rust 테스트: `r4_bridge_roundtrip_restores_original_mcpr_bytes_and_sha256`
- 1인칭·3인칭 멀티캠 Studio 실제 렌더
  - 1280×720·30fps 프로젝트에 `1인칭 캠` 비디오 트랙과 `3인칭 캠` 오버레이 트랙, 브리지 하이라이트 마커 2개를 구성했다.
  - 실제 FFmpeg H.264 출력을 만들고 ffprobe로 코덱·해상도·프레임 수·길이를 실측했다.
  - Rust 테스트: `r4_replaymod_first_third_person_multicam_real_ffmpeg`
- 증거
  - headless Chromium 캡처, `.mcpr` SHA-256 로그, 멀티캠 FFmpeg/ffprobe 결과, 전체 검증 로그: `/mnt/ssd240/evidence/fullmoon-replay/r4/`
  - 게이트 문서: `R4_GATE.md`, 파일 해시: `SHA256SUMS`

한계:

- `.mcpr` 패킷 스트림을 직접 디코딩해 카메라 영상으로 만드는 기능은 이번 R4 범위가 아니며 후속 과제로 남긴다. R4는 Studio가 소비하는 1인칭·3인칭 영상 자산이 준비된 상태의 실제 멀티캠 렌더 경로를 실측했다.

### R5 — 완성도·성능·배포 검증 (완료)

구현 및 검증 결과(2026-12-31):

- 대용량 `.mcpr` 탐색/편집 성능과 캐시 전략
  - `replaymod_list`는 화면 진입·편집마다 모든 리플레이의 ZIP을 다시 열지 않는다. 정규화 경로 키의 요약 캐시(크기·수정 시각·백업 유무로 검증, 상한 1024개)를 두어 반복 탐색은 `stat` 수준으로 끝난다.
  - 편집·복구가 성공하면 `invalidate_summary_cache`로 해당 항목을 즉시 비워 파일시스템 시각 해상도와 무관하게 최신 상태를 보여 준다.
  - 리라이트는 항목을 통째로 메모리에 올리지 않고 raw copy로 스트리밍한다. `FULLMOON_R5_LARGE_MB`로 크기를 지정한 실측 테스트(`r5_large_mcpr_discovery_and_edit_stay_responsive_and_bounded`)가 탐색·편집·복구 시간과 RSS 증가량을 기록한다.
- ReplayMod 버전 호환 매트릭스
  - Minecraft 1.16.5, 1.17.1, 1.18.2, 1.19.4, 1.20.1, 1.20.4, 1.21.1, 1.21.4(커밋된 실제 픽스처 포함)를 대상으로 메타데이터·마커·카메라·썸네일을 검증한다.
  - 구형 `thumb` 매직 헤더를 벗겨 JPEG로 표시하고, 원본 엔트리는 raw copy로 바이트 그대로 보존한다.
  - 알 수 없는 메타 필드·마커 필드·보조 타임라인 키는 편집 후에도 보존된다.
- 복구·동시성·플랫폼 경로
  - 손상/잘림/비ZIP/기록 누락/메타 누락/JSON 문법 오류·최상위 구조 오류: 목록에서 `readable=false`로 표시되고 편집은 거부되며 원본·폴더가 변하지 않는다.
  - 선택적 `markers.json` 배열 안의 개별 항목이 객체가 아니거나 `realTimestamp`가 없거나 숫자가 아니면 그 항목만 건너뛰고 나머지 리플레이·마커·카메라·썸네일을 복구한다. 재작성 시 손상된 원본 항목은 raw JSON 그대로 보존한다.
  - Studio 이미지 자산은 확장자에 맞는 literal demuxer(`png_pipe`/`jpeg_pipe`/`webp_pipe`/`bmp_pipe`/`gif`)를 사용한다. FFmpeg 기본 `image2`가 한글·공백·`[1]`·`%`가 들어간 정상 파일명을 시퀀스 패턴으로 해석해 가져오기·프레임·렌더를 막지 않도록 `probe_media_inner`·`frame_for`·`input_args`가 같은 경로 계약을 공유한다.
  - Studio 렌더의 키프레임 스케일 pre-fit은 `min(최소 키프레임 스케일, 1.0)`로 제한한다. ReplayMod 멀티캠/키프레임 타임라인에서 0초 미만·클립 길이 초과 타임스탬프가 `[0, clip.duration]`으로 클램프되고 역순 구간(`start ≥ end`)이 0.05초로 정규화된 결과가 1.2x→2.0x 같은 all-zoom-in 곡선을 만들더라도, pre-fit이 캔버스를 넘어 `pad`가 EINVAL(exit 234)·0바이트 출력으로 실패하지 않고 `zoompan` z(`scale / prefit_scale ≥ 1`)로 확대를 표현한다.
  - Studio 미디어 클립을 원본보다 길게 늘린 경우(`duration > sourceSpan / speed + clamp(freeze, 10s)`), 내보내기는 프리뷰처럼 클립 아웃포인트까지 마지막 프레임을 유지한다. `RenderGraph::build_media_layer`의 `tpad`는 클램프된 `freeze`가 아니라 실제 잔여분 `max(0, clip.duration - source_span / speed)`만큼 붙이고 `trim=duration=clip.duration`으로 자른다.
  - Studio 자동 크로스페이드는 프리뷰와 내보내기가 같은 2초 상한을 공유한다. 프런트엔드 `normalizeProject()`는 모든 `crossfade`를 0으로 초기화한 뒤 인접 겹침에서 `min(overlap, a.duration, b.duration, 2)`로 계산하고, Rust `normalize_project()`도 같은 0 초기화·`AUTO_CROSSFADE_MAX_SEC = 2.0` 상한으로 다시 계산한다. 두 6초 클립이 4초 겹쳐도 프리뷰와 내보내기 모두 `fade=t=out:st=4.0000:d=2.0000`·`fade=t=in:st=2.0000:d=2.0000`으로 렌더되어야 하며, `auto_crossfade`가 꺼진 프로젝트에는 잔여 `crossfade`가 남지 않는다.
  - Studio 배경 블러는 클립의 `backgroundBlur` 플래그가 켜져 있으면 캔버스 비율(16:9·9:16)과 무관하게 프리뷰와 내보내기가 같은 배경 레이어를 사용한다. `StudioPreview`의 media/image 클립은 `shorts` 여부로 게이트하지 않고 `0.82 × transitionAlpha` opacity와 CSS blur 배경을 마운트하며, Rust `RenderGraph::build_media_layer`도 같은 `background_blur` 플래그로 1.16× cover crop + 정규화 `boxblur` overlay를 생성한다. 배경 비디오도 전경과 같은 seek/rate/transport sync를 유지하고, 9:16 Shorts 프리셋은 `backgroundBlur=true`를 함께 켜는 별도 프리셋으로 남는다.
  - 읽기 전용 디렉터리(권한 강제 시): 편집이 `PermissionDenied`로 실패하고 `.bak`·`.part`가 남지 않는다. 읽기 전용 파일 속성은 Unix에서 원자적 교체로 처리되고 Windows에서는 접근 거부 후 재시도 정책으로 보고된다.
  - 디스크 부족 시뮬레이션(`write_rewritten_zip_into`의 실패 sink): 쓰기가 실패하고 임시 파일이 제거되며 원본·백업이 유지된다.
  - 동시 편집 4건: `EDIT_LOCK`으로 직렬화되어 마커·카메라가 모두 반영되고 최초 `.bak`이 원본과 바이트 일치하며 복구 후 원본으로 돌아간다.
  - Unix에서 편집 중 열린 읽기 핸들은 이전 inode의 완전한 원본을 계속 읽고, 새 파일은 검증된 완전한 ZIP이다. Windows의 공유/액세스 거부 재시도(`MoveFileExW`, `replace_with_retry`)는 플랫폼 공용 단위 테스트로 고정되어 있다.
  - 손상된 `.bak`은 복구를 거부하고 현재 리플레이를 건드리지 않는다. `.bak`이 없으면 안정적인 오류를 반환한다. R16부터는 복사한 임시 파일을 `snapshot_recording_sync()`로 읽어 ZIP 안전성뿐 아니라 메타데이터·마커·카메라 정보까지 검증한 뒤 원자적으로 교체한다. 따라서 ZIP 구조가 정상이어도 리플레이 정보가 손상된 백업은 교체 전에 거부하며, 거부 시 현재 파일과 백업을 바이트 그대로 보존하고 임시 파일을 정리한다.
- 접근성·카피
  - 키보드: 목록 카드(ArrowUp/Down), 타임바(ArrowLeft/Right·Home·End), 하이라이트 점프(Enter), 구간 창(Tab 포커스 트랩·Escape·포커스 복귀), 카메라 프리셋(Enter/Space).
  - 스크린리더: 구간 창 `aria-labelledby`/`aria-describedby`, 타임바 설명 연결, 시간 읽기 `aria-live`, 점프 알림용 `.sr-only` `role="status"`, `aria-pressed`/`aria-busy` 유지.
  - 대비: headless Chromium에서 실제 계산 색으로 WCAG AA를 점검하고, 라이트/다크 모두 통과를 증거로 남긴다.
  - 한국어·영어 리플레이 문구 키가 1:1로 일치하고 플레이스홀더가 같은지 계약 테스트로 고정한다. 렌더 화면의 구현 용어는 0건이다.
- 별도 승인·릴리즈 노트
  - [`REPLAY_R5_APPROVAL.md`](REPLAY_R5_APPROVAL.md): 12/31 릴리즈와 분리된 승인 체크리스트, 플랫폼 실측 상태, 롤백 계획.
  - [`REPLAY_RELEASE_NOTES.md`](REPLAY_RELEASE_NOTES.md): 미배포 릴리즈 노트 초안.
- 증거
  - `/mnt/ssd240/evidence/fullmoon-replay/r5/`: `R5_GATE.md`, `SHA256SUMS`, `performance.json`, `compatibility-matrix.json`, `recovery-scenarios.json`, `r5-ui-audit.json`, 스크린샷, 전체 명령 로그.
  - 실측 요약: 512MB `.mcpr` 편집 2,549.7ms·복구 1,324.4ms(RSS +0.3MB, SHA-256 일치), 호환 8버전·복구 12시나리오 모두 PASS, UI 28/28 checks·대비 위반 0건·400카드 60.4fps.

한계:

- Windows·macOS 실기 스모크는 이 Linux 호스트에서 실행할 수 없어 별도 승인 절차의 해당 머신 항목으로 남긴다. 코드 경로와 플랫폼 공용 단위 테스트는 완료했다.
- `.mcpr` 패킷 스트림을 직접 디코딩해 카메라 영상으로 만드는 기능은 여전히 후속 범위다.

## 3. R1–R5 데이터 흐름

```text
replay_recordings/*.mcpr ─┐
                          ├─> 안전 ZIP 검증 ─> 메타/마커/타임라인/썸네일 ─> ReplayMediaItem / ReplayInspection
replay_videos/*.mp4 ──────┘

Fullmoon 하이라이트(offsetS) + clipOffsetMs
        └─> markers.json 병합 ─┐
                               ├─> 무손실 ZIP 재작성 ─> .bak 보장 ─> 원자적 교체
원클릭 프리셋(4종)             │
        └─> timelines.json ""  ┘

id ─> ReplayStudioHandoff { mediaBin, StudioMarker[] }

restore_camera(id) ─> .bak 검증 ─> 임시 ZIP 검증 ─> 원자적 복구
reveal(id|null) ─> 파일 또는 자동 탐색 폴더 열기

[선택] ReplayMod 설치 시에만:
pinion-mod ─> pinion/replaymod-bridge/{state.json, events.jsonl}
        └─> bridge_snapshot_in ─> atMs − metaData.date 정렬 ─> apply_bridge_in
                └─> markers.json 병합 / timelines.json "" 프리셋 (기존 무손실 경로 재사용)
ReplayMod 미설치: 게이트 즉시 반환 ─> 파일·스레드·키 바인딩 0 ─> active: false

R4 UI: bridge_snapshot_in(active && highlight 존재)일 때만 "게임 중 표시 불러오기"
        └─> apply_bridge_in ─> inspect_in 즉시 갱신 ─> 마커·카메라·복원 상태 반영
1인칭 캠 + 3인칭 캠 영상 자산 ─> Studio 멀티캠 프로젝트 ─> 실제 FFmpeg 렌더 ─> ffprobe 실측
```

## 4. IPC 계약 (전체 10개)

| 명령 | 입력 | 출력 | 비고 |
| --- | --- | --- | --- |
| `replaymod_list` | 없음 | `ReplayMediaItem[]` | 자동 탐색, 읽기 실패 항목은 `readable: false` |
| `replaymod_inspect` | `id` | `ReplayInspection` | 메타·마커·카메라 경로·썸네일 data URL |
| `replaymod_thumbnail` | `id` | `string \| null` | 목록과 상세를 가볍게 유지 |
| `replaymod_apply_preset` | `ReplayPresetRequest` | `ReplayEditResult` | `orbit`/`follow`/`cinematic-pan`/`dramatic-zoom` |
| `replaymod_inject_highlights` | `ReplayHighlightRequest` | `ReplayEditResult` | 중복은 멱등하게 무시 |
| `replaymod_send_to_studio` | `ReplayStudioRequest` | `ReplayStudioHandoff` | 미디어 빈 + Studio 마커 계약 |
| `replaymod_restore_camera` | `id` | `ReplayEditResult` | 첫 원본 `.bak`으로 원자적 복구 |
| `replaymod_reveal` | `id?: string \| null` | 없음 | 파일 또는 자동 탐색 폴더를 연다 |
| `replaymod_bridge_status` | 없음 | `ReplayBridgeSnapshot` | 선택적 인게임 브리지 스냅샷, ReplayMod 미설치 시 `active: false` |
| `replaymod_bridge_apply` | `id` | `ReplayBridgeApplyResult` | 브리지의 하이라이트·프리셋을 무손실 편집 경로로 반영 |

보안 불변식:

- 웹뷰는 임의 파일 경로를 편집 명령에 넘기지 않는다. 항상 `replaymod_list`가 발급한 `id`만 사용한다.
- 읽기/쓰기 모두 같은 ZIP 검증기를 통과해야 한다.
- 쓰기 성공은 (1) 임시 ZIP 검증, (2) `recording.tmcpr` 지문 일치, (3) 교체 엔트리 바이트 일치, (4) `.bak` 존재를 모두 만족해야 한다.

## 5. ReplayMod 호환 메모

R1이 읽고 쓰는 핵심 엔트리:

- `metaData.json`: ReplayMod `ReplayMetaData` (`fileFormat: "MCPR"`, `duration`, `date`, `mcversion`, `serverName`/`customServerName`, `fileFormatVersion`, `protocol`).
- `markers.json`: 배열. 각 항목은 `realTimestamp`와 `value.name`, `value.position { x, y, z, yaw, pitch, roll }`. 개별 항목의 `realTimestamp` 누락·비숫자·비객체 손상은 그 항목만 건너뛰어 복구하고, 원본 raw 항목은 무손실 편집 시 보존한다.
- `timelines.json`: 객체. ReplayMod SimplePathing은 `""` 키를 메인 타임라인으로 읽는다. 값은 `[시간 경로, 카메라 경로]` 배열이며 각 경로는 `keyframes`, `segments`, `interpolators`를 가진다.
- `thumb.jpg` (또는 레거시 `thumb`, `thumb.png`): 썸네일.
- `recording.tmcpr`: 패킷 스트림. R1은 내용을 해석하거나 변경하지 않고 raw copy로만 보존한다.

R1의 한계:

- 패킷 스트림에서 플레이어/엔티티 좌표를 해석하지 않는다. 따라서 `follow`는 기존 마커 좌표가 2개 이상이면 그 경로를 따르고, 아니면 현재 카메라 기준의 부드러운 전진 추적 경로를 만든다.
- 프리셋은 ReplayMod가 사용하는 메인 타임라인 `""`를 갱신한다. 원본 타임라인 전체는 `.bak`에 남고, 별도 타임라인 키는 보존된다.
- `.mcpr`를 직접 Studio 영상으로 바꾸는 패킷 디코딩 단계는 후속 범위다. R1은 미디어 빈/마커 계약과 `.mp4` 가져오기 경로를 준비했고, R4는 준비된 1인칭·3인칭 자산의 실제 멀티캠 렌더를 실측했다.

## 6. 검증 명령

```bash
# Rust 단위·왕복 테스트 (격리 타깃)
cd launcher/src-tauri
CARGO_TARGET_DIR=/mnt/ssd240/build/fullmoon-replay/cargo-target \
  cargo test --offline -j 2 replaymod

# 인게임 모드 브리지 단위 테스트 + 빌드 (JDK 25)
cd pinion-mod
./gradlew --offline test
./gradlew --offline build

# 프런트엔드 계약 + 타입
cd launcher
npm test
npx tsc --noEmit
npm run build
```

증거는 `/mnt/ssd240/evidence/fullmoon-replay/`에 명령·환경·출력과 함께 저장한다. R2는 `r2-ui/` 아래 다크/라이트·1600×1000/1280×800 스크린샷, 구간/영어/Studio 인계 캡처, 명령 로그와 실측 JSON을 포함한다. R3은 `r3/` 아래 Java(`./gradlew test`·`build`)·Rust(`cargo test replaymod`)·TS(`npm test`·`tsc`) 로그, 모드 jar 엔트리, ReplayMod 미설치/의존성 스캔 결과를 포함한다. R4는 `r4/` 아래 브리지 UI 캡처, `.mcpr` SHA-256 왕복 로그, 멀티캠 FFmpeg 출력·ffprobe JSON, 전체 테스트 로그, `R4_GATE.md`·`SHA256SUMS`를 포함한다. R11은 `/mnt/ssd120/evidence/fullmoon-replay/` 아래 fix-first 실패·통과 로그, 극단 경로 프레임·프록시·출력 MP4·ffprobe JSON·필터그래프·전체 디코드 로그, `R11_GATE.md`·`R11_SHA256SUMS`를 포함한다. R12는 같은 위치에 멀티캠·키프레임 타임라인 편집의 0초 미만/클립 길이 초과 타임스탬프·역순 구간(start ≥ end) 입력이 정규화된 뒤 zoompan pre-fit이 캔버스를 넘어 FFmpeg `pad` EINVAL(exit 234)·빈 출력으로 실패하던 결함의 fix-first 실패·통과 로그, `scale=w=640:h=360`·`zoompan=z='...'/1.000000` 필터그래프, 멀티캠 출력 MP4·ffprobe JSON·전체 디코드 로그, `R12_GATE.md`·`R12_SHA256SUMS`를 포함한다. R13은 원본보다 길게 늘린 Studio 미디어 클립의 `freeze` 10초 클램프로 내보내기 후반부가 캔버스 배경으로 바뀌던 프리뷰/렌더 불일치의 fix-first 실패·통과 로그, `tpad=stop_mode=clone:stop_duration=13.0000` 필터그래프, 15초 확장 클립 출력 MP4·ffprobe JSON·픽셀 `[252,0,0]`·전체 디코드 로그, `R13_GATE.md`·`R13_SHA256SUMS`를 포함한다. R14는 2초를 넘는 자동 크로스페이드 겹침에서 프리뷰 2초·내보내기 겹침 전체로 갈라지던 페이드 길이 불일치의 fix-first 실패·통과 로그, 패치 전후 `d=4.0000`→`d=2.0000` 필터그래프·8초 출력 MP4·ffprobe JSON·3.0초/5.0초 픽셀 실측·전체 디코드 로그, `R14_GATE.md`·`R14_SUMMARY.md`·`R14_SHA256SUMS`를 포함한다. R15는 16:9 Studio 배경 블러 프리뷰 누락의 fix-first 실패·통과 로그, 실제 `StudioPreview` SSR 렌더 HTML, blur on/off 16:9 출력 MP4·ffprobe JSON·필터그래프·corner/center 픽셀·전체 디코드 로그, `R15_GATE.md`·`R15_SUMMARY.md`·`R15_SHA256SUMS`를 포함한다. 실제 빌드 산출물과 증거는 저장소에 커밋하지 않는다.
