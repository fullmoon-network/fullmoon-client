# Fullmoon PUBG 클립 지원 — 최종 검증 및 마감 상태

- 작성 시각: 2026-12-27 KST
- 워크트리: `/mnt/ssd120/lane-fullmoon-pubg` (branch `feat/clips-pubg`)
- 빌드 타겟: `launch.sh` 미지정으로 `CARGO_TARGET_DIR=/mnt/ssd240/build/cargo-target/fullmoon-pubg`
- 작업 영역: `launcher/src-tauri` (Rust core), `launcher/src` (Tauri webview UI)
- 증거 원칙: 모든 실행 로그·측정 JSON·스크린샷·E2E 스크립트는 git 저장소 밖의 `/mnt/ssd120/evidence/fullmoon-pubg/`에 보관한다. 저장소에는 코드·테스트·이 문서만 커밋한다.
- 계약 기준: `/mnt/ssd120/lane-fullmoon-clips-sns/web/docs/clips-api.md` (v2, PUBG + Minecraft)

## 1. BattlEye 비침투 안전성 최종 점검

결론: PUBG 경로에는 **게임 프로세스 메모리 읽기, 코드/데이터 주입, API/그래픽 후킹, 네트워크 패킷 조작이 0건**이다. 경계는 OS가 공개한 프로세스/창 메타데이터와 외부 화면 캡처, 게임이 스스로 저장한 로컬 리플레이 파일 읽기뿐이다.

| 경로 | 사용하는 정보/API | 안전성 경계 |
|---|---|---|
| `launcher/src-tauri/src/game.rs` | Linux `/proc/<pid>/comm`, `/proc/<pid>/cmdline`; Windows `CreateToolhelp32Snapshot`(ToolHelp) + `EnumWindows`/`GetWindowTextW`/`GetWindowThreadProcessId`/`IsWindowVisible` | 프로세스 이름·명령줄·창 제목만 조회한다. `OpenProcess`, `ReadProcessMemory`, `WriteProcessMemory`, `VirtualAllocEx`, `CreateRemoteThread`, `SetWindowsHookEx`, `ptrace`, `process_vm_readv`, `/proc/<pid>/mem` 호출 없음 |
| `launcher/src-tauri/src/recorder.rs` | PUBG 프로필: Windows OBS `monitor_capture`(OS 디스플레이 캡처), macOS `screen_capture`, Linux `xcomposite_input`; Linux CPU 경로는 `xreplay`의 `ffmpeg x11grab` + Pulse 기본 출력 monitor AAC(가능 시) | PUBG는 `game_capture`(그래픽 후킹/주입 경로)를 사용하지 않는다. 테스트 `game_profiles_choose_non_invasive_pubg_capture`가 `kind != "game_capture"`를 강제한다 |
| `launcher/src-tauri/src/pubg_events.rs` | ffmpeg 외부 화면 읽기: Linux `x11grab -framerate 3 -window_id …`, Windows `gdigrab -framerate 3 title=…`; 640×360 rgb24 3 Hz, 1 thread, 1 filter thread, 2 ROI 분석 | 게임 프로세스에 접속/주입/후킹하지 않는다. 테스트 `capture_paths_are_os_screen_readers_only`가 `game_capture`·`inject`·`d3d11` 부재를 검증한다 |
| `launcher/src-tauri/src/pubg_replay.rs` | PUBG가 로컬에 기록한 `.replay`/`.rofl`/`.json` 파일을 최대 head 4 MiB + tail 1 MiB만 읽어 JSON/key-value 메타데이터 파싱 | 실행 중인 게임 프로세스를 열지 않는다. 파일 시스템 I/O만 수행한다 |
| `launcher/src-tauri/Cargo.toml` | Windows 전용 `windows-sys` feature에 `Win32_System_Diagnostics_ToolHelp`, `Win32_UI_WindowsAndMessaging`만 추가 | 메모리/프로세스 조작 feature나 새 FFI 크레이트 없음 |
| `launcher/src/screens/*`, `launcher/src/state/store.tsx` | UI 필터·배지·PUBG 이벤트 토스트/WebAudio chime | 게임 프로세스와 직접 상호작용하지 않음 |

정적 점검: 변경/신규 파일 전체에서 `ReadProcessMemory`, `WriteProcessMemory`, `OpenProcess`, `VirtualAlloc`, `CreateRemoteThread`, `SetWindowsHookEx`, `/proc/<pid>/mem`, `process_vm_readv`, `ptrace` 호출은 0건이다. (문자열이 등장하는 곳은 위 안전 경계를 설명하는 주석과 이를 금지하는 단위 테스트의 assertion뿐이다.)

정직한 한계: 이 호스트에는 실제 PUBG/Steam/Proton + BattlEye 런타임이 없어 라이브 세션에서의 BattlEye 오탐 여부를 실행 검증하지 못했다. 위 결과는 코드 정적 점검 + 단위 테스트로 강제한 경계이며, Windows/macOS 실게임 검증은 별도 실기 테스트가 필요하다.

## 2. Clips API v2 PUBG 계약 정합성

기준 문서: `/mnt/ssd120/lane-fullmoon-clips-sns/web/docs/clips-api.md`

- 업로드: `POST /api/clips`, `multipart/form-data`, `Authorization: Bearer <fmc_…>`, 필드 순서 `meta` → `file` → `thumbnail`. 실제 E2E에서 `form.keys() == ["meta","file","thumbnail"]` 확인.
- 공통 `meta`: `durationS`는 0보다 크고 ≤600, `events`는 ≤50이고 각 항목의 `kind`가 비어 있지 않으며 `0 ≤ offsetS ≤ durationS + 0.5`, `title`은 trim 후 ≤80자.
- PUBG `meta`: `game: "pubg"`, `map` 1..60자, `gameMode` 1..40자, `clipStartUtc` RFC3339 instant, 선택 `matchId`, 선택 `title`.
  - 자동 제목을 원할 때는 `title` 키를 아예 보내지 않아 서버가 `에란겔 · N킬`을 파생하게 한다.
  - 트리밍 시 `clipStartUtc`를 master 시작 시각 + `edit.start`초만큼 이동한다. `editor::clips_export`와 UI `pubgClipStart` 모두 동일 규칙이다.
  - `events`는 트리밍 구간 안의 이벤트만 `offsetS`로 전송하고, 구간 밖 이벤트는 제외된다.
- 파일: 영상은 H.264 MP4, ≤300 MiB; 썸네일은 JPEG, ≤5 MiB (서버 매직바이트 sniff 대상).
- 서버 응답: 201 `{ clip: { id: "clp_…" } }`를 검증하고 `https://fullmoon.ink/clips/<id>`를 반환한다.
- 기존 로컬 업로드 큐 호환: `Publication.game`이 없는 예전 큐 항목은 이 런처 내부에서 Minecraft로 해석된다(로컬 v1 큐가 모두 Minecraft였음). 새 PUBG 업로드는 항상 `game: "pubg"`를 명시한다.
- 서버 v1 호환성(게임 미지정 = PUBG)은 서버 계약의 몫이며, 이 런처는 새 업로드에 `game`을 명시해 모호성을 만들지 않는다.

계약 검증 증거:
- `launcher/src-tauri/src/social.rs` 단위 테스트 `pubg_v2_contract`: 필수 필드·길이 상한·RFC3339·이벤트 상한·빈 제목 생략·`matchId` trim·잘못된 game 거부를 확인.
- `/mnt/ssd120/evidence/fullmoon-pubg/pubg-e2e-result.json`: 로컬 검증 서버가 **실제 SNS v2 `validateMeta`·`sniffVideo`·`sniffImage`·`deriveTitleFor`·`buildDiscordPayload`**를 import해 실행한 결과.
- `/mnt/ssd120/evidence/fullmoon-pubg/pubg-e2e-server.mjs`: 위 검증 서버 스크립트.
- `/mnt/ssd120/evidence/fullmoon-pubg/pubg-e2e-cargo.log`: `social::tests::real_pubg_multipart` 1 passed / 0 failed (2.72초).

## 3. 실측 수치

### 3.1 PUBG 이벤트 감지 정확도 및 분석 CPU — 합성 HUD 픽스처

증거: `/mnt/ssd120/evidence/fullmoon-pubg/pubg-measure.log` (release 빌드, `pubg_events::tests::measure_accuracy_and_cpu`)

| 해상도 | 케이스 | 감지 | 정확도 | 오탐 | 조용한 프레임 | analyze 평균 | p95 | 최대 | 3 Hz 기준 분석 CPU(1코어 대비) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1920×1080 | 7 | 7 | 1.0 (100%) | 0 | 60 | 0.566376 ms | 1.674205 ms | 3.307921 ms | 0.169913% |
| 2560×1440 | 7 | 7 | 1.0 (100%) | 0 | 60 | 0.446426 ms | 0.676949 ms | 1.954560 ms | 0.133928% |

- `test result: ok. 1 passed; 0 failed; 125 filtered out; finished in 4.61s`
- 케이스: `kill`, `knock`, `headshot`(+`kill` 동반), `kill`, `knock`, `chicken_dinner`, `death` — 모두 기대 이벤트를 감지.
- 한계: 실제 PUBG 경기 화면이 아니라 테스트가 만든 합성 HUD/배너 프레임에서의 측정이다.

### 3.2 외부 화면 리더 프로세스 CPU — Xvfb + X11grab

증거: `/mnt/ssd120/evidence/fullmoon-pubg/pubg-screen-reader-cpu.json`, 실행 스크립트 `/mnt/ssd120/evidence/fullmoon-pubg/measure_screen_reader.py`

파이프라인: `ffmpeg x11grab 3fps -> scale 640x360 rgb24 -> pipe`, Xvfb에서 창을 80 ms마다 이동시켜 손상 프레임을 지속 발생시킨 조건.

| 해상도 | 측정 시간 | 읽은 프레임 | 실효 FPS | ffmpeg CPU 시간 | ffmpeg CPU(1코어 대비) |
|---|---:|---:|---:|---:|---:|
| 1920×1080 | 12.09 s | 34 | 2.81 | 0.25 s | **2.07%** |
| 2560×1440 | 12.10 s | 34 | 2.81 | 0.25 s | **2.07%** |

- 위 2.07%는 **ffmpeg 화면 리더 프로세스 단독** 측정이다. 3.1의 분석 CPU(1080p 0.17%, 1440p 0.13%)와는 별도 실행이며, 실제 PUBG를 대상으로 합산 측정한 수치라고 주장하지 않는다.
- 한계: 실제 PUBG 창이 아니라 Xvfb 위 합성 `xmessage` 창을 이동한 조건이다.

### 3.3 PUBG v2 멀티파트 업로드 E2E — 실제 SNS v2 순수 검증기

증거: `/mnt/ssd120/evidence/fullmoon-pubg/pubg-e2e-result.json`, `/mnt/ssd120/evidence/fullmoon-pubg/pubg-e2e-cargo.log`, `/mnt/ssd120/evidence/fullmoon-pubg/upload-e2e/request.json`

- `ok: true`; multipart 필드 순서 `["meta","file","thumbnail"]`
- `game: "pubg"`, `map: "Erangel"`, `gameMode: "squad-fpp"`, `clipStartUtc: "2026-12-26T12:00:01.000Z"`, `durationS: 3`, `matchId: "match.bro.official.pc-2018-e2e"`
- 이벤트 4개: `kill` 0초, `headshot` 0.5초, `knock` 1초, `chicken_dinner` 2초. 트리밍 밖 `death` 이벤트는 제외됨.
- 빈 `title`은 키 자체를 생략해 서버 파생 제목을 사용: `에란겔 · 1킬`
- 영상: **1,494,225 bytes**, `mp4` 매직바이트 확인
- 썸네일: **11,595 bytes**, `jpg` 매직바이트 확인
- Discord embed: 제목 `에란겔 · 1킬`, 색상 `15057019` (`0xe5c07b`), 필드 `배그 · 에란겔`, `처치 · 노크 · headshot`, `테스터`, `0:03`; 비디오/썸네일 절대 URL 포함
- 진행률 콜백: 8, 17, 26, 35, 43, 52, 61, 70, 78, 87, 96, 99%
- 반환 URL: `https://fullmoon.ink/clips/clp_0123456789abcdef`
- 한계: 실서비스 서버·Oracle DB·실제 Discord webhook으로의 네트워크 전송이 아니라, 로컬 HTTP 서버에 실제 SNS v2 검증기를 붙인 E2E이다.

### 3.4 PUBG UI/접근성/테마 E2E — headless Chromium + MockCore

증거: `/mnt/ssd120/evidence/fullmoon-pubg/final3-ui.log`, `/mnt/ssd120/evidence/fullmoon-pubg/ui/report.json`, `/mnt/ssd120/evidence/fullmoon-pubg/ui/*.png`, 실행 스크립트 `/mnt/ssd120/evidence/fullmoon-pubg/ui.mjs`

- 결과: `screens=40 checks=124 errors=0`
- 구성: `ko-dark`, `ko-light`, `en-dark`, `en-light` × 10 화면 = 40개 스크린샷, 124개 DOM assertion, overflow/콘솔 오류 0
- 확인 항목: 게임 필터(전체/PUBG/Minecraft/빈 상태), 카드 게임 배지, PUBG 에디터의 리플레이 메타 주석(맵/모드/킬/순위), 이벤트 마커(`처치`, `헤드샷`, `기절`, `치킨 디너`), PUBG 게시 폼의 맵/모드 프리필, 업로드 큐 PUBG 배지/상태, 트림 시 `clipStartUtc` 이동(`2026-12-26T11:29:31.000Z`), `matchId` 전달, 빈 제목 전달, Discord 공유 동작, `clips://pubg-event` 토스트와 3초 포스트롤 안내
- 한계: 패키징된 Tauri 앱의 실 OS 창이 아니라 headless Chromium에서 `MockCore`로 구동한 UI 검증이다. 실 Tauri WebKitGTK 확인 범위는 아래 3.5의 select 렌더링과 3.6의 미리보기 재생 경계다.

### 3.5 패키징 Tauri WebKitGTK 실창 — 클립 편집기 select 닫힘·열림 팝업 테마 경계

증거: `/mnt/ssd120/evidence/fullmoon-pubg/tauri-app/run1/probe-editor.png`, `probe-editor-crop.png` (닫힘 수정 전), `/mnt/ssd120/evidence/fullmoon-pubg/webview-dark-editor.png`, `webview-light-editor.png`, `webview-select-contrast.json`, `tauri-app/run2/probe_webkit_select.sh`, `tauri-app/run3/open-{dark,light}.png`, `tauri-app/run3/webview-select-popup-before.json`, `tauri-app/run3/probe_select_popup2.sh` (팝업 수정 전), `/mnt/ssd120/evidence/fullmoon-pubg/tauri-app/popup-after-19m54A/open-{dark,light}.png`, `tauri-app/popup-after-19m54A/webview-select-popup-after.json`, `tauri-app/popup-after-19m54A/probe_select_popup2.sh` (팝업 수정 후), `webview-select-popup-contrast.json`

- 발견(닫힘): 패키징 Tauri 앱의 WebKitGTK 실창(1280×820, Xvfb)에서 다크 테마 클립 편집기의 `<select>` 2개가 `.input`의 surface/text 색을 무시하고 플랫폼 기본 흰 배경으로 그려졌다. 밝은 텍스트가 흰 배경에 묻혀 읽을 수 없었다(선택 영역 대표 배경 `#F3F3F3`, `--text` `#F4F6FB`, WCAG 대비 1.03:1).
- 수정(닫힘): `launcher/src/styles/ui.css`에 `select.input`의 `-webkit-appearance: none`/`appearance: none`, `background-color: var(--surface)`, `color: var(--text)`, CSS 화살표와 `option` 색을 명시했다. `launcher/scripts/clips-contract.test.ts`에 두 `<select>`가 `.input`을 유지하고 WebKit-safe 규칙이 남아 있는지 검증하는 회귀 테스트를 추가했다.
- 실측(닫힘): 수정한 코드로 빌드한 Tauri 앱을 다크/라이트 테마에서 각각 실행해 편집기를 캡처했다. 두 테마 모두 선택 항목과 화살표가 읽혔다. 선택 영역 대표 배경은 다크 `#191F32`, 라이트 `#FDFDFD`였고 테마 `--text` 기준 WCAG 대비는 각각 15.13:1, 16.92:1이다.
- 추가 발견(열림): 실제 Tauri WebKitGTK 앱에서 `<select>`를 열면 네이티브 팝업이 다크/라이트 테마와 무관하게 흰 배경 `#FFFFFF`에 검정 텍스트 `#000000`, 선택 행 `#3584E4`로 떴다. 다크 테마에서 흰 팝업이 튀어 테마 일관성이 깨졌다. CSS `color-scheme: dark` 단독으로는 팝업이 바뀌지 않았고(격리 MiniBrowser `open-noscheme.png` vs `open-dark.png` 동일), GTK 테마가 팝업 색을 결정했다.
- 수정(열림): `launcher/src-tauri/src/native_theme.rs`에 `settings.theme` → `tauri::Theme` 매핑을 추가하고, 앱 시작(`main.rs`)과 `settings_set`(`commands.rs`)에서 `window.set_theme()`을 적용해 Linux GTK의 per-application dark-theme 플래그를 동기화했다. 테마 매핑 회귀 테스트 2개를 추가했다.
- 실측(열림): 수정 바이너리를 다크/라이트 설정으로 실제 Tauri WebKitGTK 1280×820 Xvfb에서 재실행했다. 다크 팝업은 bbox `307,541,524,624`, 배경 `#2D2D2D`, 텍스트 `#FFFFFF`(대비 13.77:1), 선택 행 `#15539E`(선택 텍스트 대비 7.60:1)로 바뀌었고, 라이트 팝업은 `#FFFFFF`/`#000000`(21.00:1)을 유지했다. 게이트는 `cargo test` 119 passed/0 failed/10 ignored, `custom-protocol` 빌드 성공, `npm test` 57/57 및 `npm run build` 성공이다(`native-theme-cargo-gate.log`, `native-theme-npm-gate.log`).
- 한계: 열린 팝업 실측은 앱 시작 시 설정값을 다크/라이트로 각각 재실행한 경계다. `settings_set` 런타임 경로는 같은 `window.set_theme()` API를 사용하지만 별도 UI 클릭 캡처는 하지 않았다. 전체 화면 UI E2E는 여전히 headless Chromium + MockCore이며 Windows/macOS 실기는 미검증이다.

### 3.6 패키징 Tauri WebKitGTK 실창 — 클립 미리보기 재생 불가 → 캐시 Blob 프록시

증거: `/mnt/ssd120/evidence/fullmoon-pubg/tauri-app/run4/editor-settled.png` (수정 전), `/mnt/ssd120/evidence/fullmoon-pubg/preview-proxy/before-analysis.json`, `/mnt/ssd120/evidence/fullmoon-pubg/tauri-app/run9/probe_preview.sh`, `/mnt/ssd120/evidence/fullmoon-pubg/tauri-app/run9/probe.log`, `/mnt/ssd120/evidence/fullmoon-pubg/tauri-app/run9/{cold,warm}-analysis.json`, `/mnt/ssd120/evidence/fullmoon-pubg/preview-proxy/{real-proxy.log,cargo-test.log,cargo-build.log,npm-gate.log}`

- 발견: 패키징 Tauri(WebKitGTK 2.54.3) 클립 편집기에서 로컬 `asset://` 영상이 재생되지 않았다. 수정 전 픽셀 통계는 `large_hue_bins=0`, `colorbar_total=56`(노랑), `loaded=false`, `video_bbox=null`로 프레임이 전혀 그려지지 않았고 UI는 바로 외부 플레이어 버튼으로 떨어졌다. Tauri 2.11은 Linux GStreamer용 custom-scheme 핸들러를 제공하지 않고, 설치된 GStreamer에도 H.264/HEVC 디코더가 없었다.
- 수정: `launcher/src-tauri/src/editor.rs`에 `clips_preview_proxy` 명령을 추가해 `<clips>/.preview/`에 소스 크기·mtime 지문 기반 캐시 WebM(VP8/libvpx `realtime`, `cpu-used=8`, `crf=32`, Opus 48 kHz mono, 최대 1280×720, 2 threads/1 filter thread, 메타데이터 제거)을 지연 생성하고 IPC로 원시 바이트를 반환한다. `launcher/src/core/video.ts`는 이를 `Blob({type:"video/webm"})` + `URL.createObjectURL`로 재생한다. `ClipEditor.tsx`는 native→proxy→failed 3단계로 재시도하고, 프록시 생성 중 로딩 오버레이(`clips.preparingPreview`)를 표시한 뒤 두 경로가 모두 실패할 때만 외부 플레이어 버튼을 노출한다. CSP `media-src`에 `blob:`을 추가했고, 클립 삭제 시 캐시·지문을 함께 지운다.
- 실측(CLI, 실제 클립): `run5/cli-proxy.log` — `bytes=598468`, `duration=8.008 s`, `encode_ms=2373`, `cache_ms=0`, 1 passed / 0 failed. 두 번째 호출은 파일 mtime 변경 없이 같은 바이트를 반환했다.
- 실측(Tauri WebKitGTK 1280×820 Xvfb, 최종 빌드): `run9` — cold 로드 `8080ms`, warm 로드 `4038ms`, 캐시 WebM `611128` bytes, `cache_before_after_equal=yes`. 두 회차 모두 실제 컬러바 프레임이 `video_bbox=363,153,916,464`(554×312), `large_hue_bins=6`, `colorbar_total=149242`(cold)/`163312`(warm), `video_sampled_unique_colors=5943`(cold)/`4936`(warm)로 렌더링됐다. 수정 전 `loaded=false` 대비 실제 재생이 확인됐다. 이미지 직접 열람 없이 `preview-proxy/analyze.py` 픽셀 통계만 사용했다.
- 게이트: `cargo test` 121 passed / 0 failed / 11 ignored (5.20 s), `cargo build --features custom-protocol` 성공(13.22 s), `npm test` 58/58 + `npm run build` 성공.
- 한계: Xvfb Linux WebKitGTK 2.54.3 실창 1경계이며 Windows/macOS 실기, 오디오 청취 품질, 시킹 중 정확한 프레임 동기화는 미검증이다. 프록시는 첫 요청 시 FFmpeg로 생성하므로 cold 로드가 warm보다 느리다.

### 3.7 Linux CPU 경로 출력 오디오 — 무음 → Pulse 기본 출력 monitor AAC 캡처

증거: `/mnt/ssd120/evidence/fullmoon-pubg/linux-audio/run3/{analysis.json,test.log,audio-capture.mp4}`, `/mnt/ssd120/evidence/fullmoon-pubg/linux-audio/run2/{test.log,analysis.json}` (수정 전 무음 진단), `/mnt/ssd120/evidence/fullmoon-pubg/linux-audio/{cargo-test.log,cargo-build.log,run_capture.sh,analyze_capture.py}`

- 발견: Linux CPU 폴백 `xreplay`가 FFmpeg `x11grab` 영상만 기록하고 `-an`으로 오디오를 버려 클립이 무음이었다. 첫 수정 실측(run2)에서는 재생 명령이 출력 URL 없이 종료되어 AAC 트랙은 생성됐지만 PCM RMS `0.0`(전체 무음)임을 수치로 확인했다. 재발 방지를 위해 ignored 실측 테스트가 재생 종료 상태와 디코딩 PCM RMS를 검증하도록 강화했다.
- 수정: `launcher/src-tauri/src/xreplay.rs`에서 `pactl get-default-sink`(구버전 fallback `pactl info`, `LC_ALL=C`)와 FFmpeg Pulse demuxer 지원을 확인한 뒤 기본 출력 sink의 `.monitor`만 `-f pulse -i`로 캡처한다(마이크 소스 미사용). 영상은 기존 `x11grab` 30 fps → 1280×720 이하 libx264 `ultrafast`·2 threads·1초 GOP RAM 세그먼트를 유지하고, 오디오는 AAC `128k`/48 kHz stereo로 mux한다. Pulse 서버·도구·FFmpeg demuxer가 없으면 `linux audio capture unavailable; recording video only` 로그 후 기존 `-an` 영상 전용으로 폴백한다.
- 실측(프로덕션 `xreplay::record` → `save` 경로, Xvfb + xfwm4 + 격리 PulseAudio null sink에서 실제 H.264/AAC 8초 클립 재생): `bytes=744102`, 전체 `6.0225 s`, 영상 H.264 `1124×720` 180프레임 `6.000 s`, 오디오 AAC 48 kHz 2ch `6.0225 s`, 디코딩 PCM RMS `1847.3`(`-24.98 dBFS`), 지배 주파수 `440 Hz`(원본 `-21.08 dBFS`·`440 Hz`), 250ms 블록 `loud=10 / silent=12`, 스트림 중간 20ms 무음 `0`·최대 `0 ms`, 오디오/영상 길이 차 `0.0225 s`. Pulse monitor가 유휴인 상태에서도 `idle_segments=2`로 캡처가 멈추지 않았고, 실측 테스트가 최종 `segments=6`과 PCM RMS `1847.3`을 검증했다. 이미지 직접 열람 없이 `ffprobe`/PCM 수치만 사용했다.
- 게이트: `cargo test` 124 passed / 0 failed / 12 ignored (6.69 s), `cargo build --features custom-protocol` 성공(22.07 s). 프론트엔드 변경은 없어 기존 `npm test` 58/58·`npm run build` 결과를 유지한다.
- 한계: Xvfb와 격리 PulseAudio null sink에서 실제 8초 MP4 오디오를 재생한 경계이며, 실제 PUBG/Proton/BattlEye 라이브 경기 출력·다중 출력 장치 전환·Windows/macOS 오디오·오디오 품질 청취는 미검증이다. `pactl`/Pulse 호환 서버가 없는 환경은 영상 전용으로 폴백한다.

### 3.8 Wayland 지원 — sway/wlroots wlr-screencopy 다중 출력 선택 (기록·이벤트 프레임)

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-output/{run-1798357112/{capture-test.log,event-test.log,ffprobe.json,wayland-capture.mp4},cargo-test.log,cargo-build.log,start_sway_multi.sh,run_measure.sh,gate.sh}`

- 발견: 초기 wlr-screencopy 구현은 compositor의 첫 `wl_output`만 캡처해 게임 창이 다른 출력에 있으면 배경만 녹화됐다. sway headless 2출력에서 기본 출력 `HEADLESS-2`(800×600·파랑)와 대상 `HEADLESS-1`(1024×576·빨강)을 분리해 재현했다.
- 수정: `launcher/src-tauri/src/wayland_capture.rs`의 `connect_for_pid(pid)`가 sway IPC `get_tree`(compositor 메타데이터만 사용)로 PID가 현재 표시된 workspace의 출력을 찾고, 모든 `wl_output` v4 `name` 이벤트를 수집해 일치하는 출력에 `zwlr_screencopy_manager_v1::capture_output`을 호출한다. `xreplay::record`와 `pubg_events::run` 경로가 `connect_for_pid`를 사용한다. sway IPC·출력명이 없으면 첫 출력으로 폴백한다.
- 실측(sway 1.10.1 headless + `WLR_RENDERER=pixman`, `weston-simple-shm` 실제 Wayland 클라이언트를 `HEADLESS-1`로 이동, 프로덕션 ignored 테스트): 선택 원시 프레임 `HEADLESS-1` `1024×576` BGR `32,32,192`; 녹화 MP4 `946,365 B`/`6.000 s`/H.264 `1280×720` `30/1` `180 frames`/`6 segments`, 디코딩 배경 `RGB 190,32,31`, 4fps 샘플 `24 frames` 평균 luma `84.82`·최대 프레임 차이 `1.50`. 이벤트 프레임 `6/6`(각 `691,200 B`, 평균 RGB `89.84`, 최대 프레임 차이 `2.21`). 이미지 직접 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **131 passed / 0 failed / 14 ignored** (5.54 s), `cargo build --features custom-protocol` 성공(28.71 s). 프론트엔드 변경은 없어 기존 `npm test` 58/58·`npm run build` 결과를 유지한다.
- 한계: sway/wlroots의 `zwlr_screencopy_manager_v1` 경로만 구현·실측했다. GNOME/KDE 등 xdg-desktop-portal ScreenCast 기반 Wayland, 실제 GPU(DRM render node), XWayland 혼합 세션, PUBG/Proton/BattlEye 실제 Wayland 경기, Wayland 게임 FPS 영향은 미검증이다. Wayland 캡처는 창 단위가 아니라 출력 전체를 읽으며, sway 외 compositor나 PID/출력명이 없으면 첫 출력으로 폴백한다.

### 3.9 Wayland 창 준비 대기·혼합 세션 백엔드 선택

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-ready/{run-1798358537/{pure-test.log,mixed-test.log,pure.mp4,mixed.mp4,outputs.json,sway.conf,sway.log,xvfb.log},cargo-test.log,cargo-build.log,start_sway_ready.sh,run_measure.sh}`

- 발견: 게임 프로세스는 감지됐지만 Wayland 창이 아직 매핑되지 않은 시작 순간 `xreplay::select_backend`가 첫 출력을 즉시 선택해 게임 창이 다른 출력에 있으면 배경을 녹화할 수 있었다. 또한 `DISPLAY`가 함께 있는 세션에서는 네이티브 Wayland 창도 X11 창 탐색 8초를 기다렸다.
- 수정: `launcher/src-tauri/src/wayland_capture.rs`의 `sway_view_in_tree`가 sway IPC 트리에서 PID view의 `shell`을 판별해 `xwayland`와 네이티브 Wayland를 구분한다. `launcher/src-tauri/src/xreplay.rs`의 `select_backend`는 네이티브 Wayland view가 나타날 때까지 최대 8초 기다린 뒤 해당 출력으로 캡처를 시작하고, XWayland view는 기존처럼 X11 창을 우선한다. sway 외 compositor나 view가 끝까지 없을 때는 기존 첫 출력 폴백을 유지한다.
- 실측(sway 1.10.1 headless 2출력, `sleep 1.5; exec weston-simple-shm`로 창 매핑을 지연하고 `for_window`로 빨강 `HEADLESS-1`에 배치, 프로덕션 ignored 테스트): 순수 Wayland는 `ready_ms=1594`, `Wayland capture output: HEADLESS-1`, MP4 `961,285 B`/`6.000 s`/H.264 `1280×720` `30/1` `180 frames`/`6 segments`, 디코딩 배경 `RGB 190,32,31`; `DISPLAY=:99`(Xvfb 빈 X11 서버) 혼합 환경은 `ready_ms=1603`, `961,925 B`/`6.000 s`, 같은 red 배경을 확인했다. 이미지 직접 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **132 passed / 0 failed / 15 ignored** (5.23 s), `cargo build --features custom-protocol` 성공(14.34 s). 프론트엔드 변경은 없어 기존 `npm test` 58/58·`npm run build` 결과를 유지한다.
- 한계: 이 호스트에 Xwayland 바이너리가 없어 실제 XWayland 서버·창은 미검증이며, `DISPLAY+WAYLAND_DISPLAY` 혼합 환경에서 지연 제거만 실측했다. sway 외 compositor의 첫 출력 폴백, GNOME/KDE xdg-desktop-portal ScreenCast, 실제 PUBG Wayland 경기·게임 FPS는 미검증이다.

### 3.10 Wayland 이벤트 감지기 창 준비 대기

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-event-ready/{run-1798360392/{pure-test.log,mixed-test.log,outputs.json,sway.conf,sway.log,xvfb.log},cargo-test.log,cargo-build.log,start_sway_event.sh,run_measure.sh}`

- 발견: `pubg_events::run`은 재생 버퍼가 준비되자마자 `WaylandCapture::connect_for_pid`를 호출해, 창이 아직 매핑되지 않은 다중 출력 sway 세션에서 첫 출력을 이벤트 감지 대상으로 선택할 수 있었다. 3.9에서 녹화 경로에 추가한 창 준비 대기가 이벤트 감지 경로에는 빠져 있었다.
- 수정: `SwayView::capture_ready`로 백엔드 준비 조건을 공유하고, `pubg_events::select_linux_target`이 네이티브 Wayland view가 나타날 때까지 최대 8초 기다린 뒤 올바른 출력에서 이벤트 프레임을 시작한다. XWayland는 X11 창을 우선하고, sway 외 compositor나 view 미검출 시 첫 출력 폴백을 유지한다.
- 실측(sway 1.10.1 headless 2출력: 첫 출력 `HEADLESS-2` 800×600, 대상 `HEADLESS-1` 1024×576 빨강; `sleep 1.5; exec weston-simple-shm` 지연, 프로덕션 ignored 테스트): 순수 Wayland `ready_ms=1632`, `DISPLAY=:99`(Xvfb 빈 서버) 혼합 `ready_ms=1637`; 두 회차 모두 `HEADLESS-1`·`1024×576`·코너 BGR `32,32,192`·`1 passed/0 failed`(1.63/1.64 s). 이미지 직접 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **133 passed / 0 failed / 16 ignored** (5.31 s), `cargo build --features custom-protocol` 성공(15.21 s). 프론트엔드 변경은 없어 기존 `npm test` 58/58·`npm run build` 결과를 유지한다.
- 참고: 첫 전체 `cargo test`에서 기존 `pubg_replay::tests::key_value_and_sidecar_files_are_supported`가 이 파일시스템의 mtime 동률로 1회 실패했고, 재실행 133/0/16 통과. 해당 코드는 이번 경계에서 수정하지 않았고 3.11에서 결정적 tie-breaker로 해결했다.
- 한계: 이번 회차는 이벤트 감지기의 창 준비 대기만 실측했다. 호스트 기본 Xwayland 바이너리가 없어 XWayland 혼합 세션의 프로덕션 선택 경로, sway 외 compositor, GNOME/KDE 포털 Wayland, 실제 PUBG Wayland 경기·게임 FPS는 미검증이다.

### 3.11 PUBG 리플레이 최신 선택 결정성

증거: `/mnt/ssd120/evidence/fullmoon-pubg/pubg-replay-tiebreak/{replay-loop-01.log..replay-loop-10.log,gate.log,cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,run_measure.sh}`

- 발견: `pubg_replay::latest_in`이 mtime만으로 정렬해, 같은 mtime의 `.replay`와 `.json` sidecar가 있으면 `read_dir` 순서에 따라 선택이 달라졌다. 파일시스템 mtime 해상도가 낮은 환경에서 `key_value_and_sidecar_files_are_supported`가 간헐 실패했고, 프로덕션에서도 다중 리플레이/사이드카 선택이 비결정적일 수 있었다.
- 수정: `sort_candidates`가 `mtime desc` 뒤 `path asc`를 2차 tie-breaker로 적용한다. 테스트는 `File::set_modified`로 명시적 mtime을 설정하고, 동일 mtime에서 입력 순서를 뒤집어도 `match-abc.json`이 결정적으로 선택되는 회귀 테스트를 추가했다.
- 실측: `pubg_replay::tests` 10회 연속 실행 모두 `6 passed / 0 failed`(10/10, 각 144 filtered), 전체 `cargo test` **134 passed / 0 failed / 16 ignored** (5.28 s), `cargo build --features custom-protocol` 성공(19.57 s), Node 22 `npm test` **58 passed / 0 failed**. 이미지 열람 없이 수치만 사용했다.
- 한계: 실제 PUBG 리플레이/사이드카 생성기와의 동시 쓰기·다중 경기 연속 플레이 실기 검증은 여전히 미검증이다.

### 3.12 XWayland `_NET_WM_PID` 없는 창 제목 기반 연결

증거: `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-mixed/{run-1798362309/{record-test.log,event-test.log,ffprobe.json,xwayland-window.mp4,outputs.json,sway.log,sway.conf},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,run_measure.sh,start_sway_xwayland.sh,prepare_xwayland.sh,debs/}`

- 발견: sway가 PID에 해당하는 view를 XWayland(`shell=xwayland`)로 식별해도 XWayland 클라이언트가 `_NET_WM_PID`를 게시하지 않으면 PID 기반 X11 창 탐색이 실패했다. 녹화·이벤트 감지 모두 X11 창을 찾지 못해 8초를 기다린 뒤 Wayland 출력 전체 캡처로 폴백할 수 있었다.
- 수정: `wayland_capture::sway_view_in_tree`가 sway IPC 트리의 view `name`(제목)을 함께 반환하고, XWayland view(`native: false`)에 제목이 있으면 `xreplay::select_backend`와 `pubg_events::select_linux_target`이 `_NET_CLIENT_LIST`에서 정확히 같은 제목의 X11 창이 유일할 때만 그 창을 고른다. 제목이 없거나 중복이면 기존 PID 탐색·Wayland 폴백을 유지한다.
- 실측(Debian `xwayland` 24.1.6 + `libxcvt0`를 레포 밖에 추출해 `WLR_XWAYLAND`로 지정, sway 1.10.1 headless 1출력 `HEADLESS-1` 1024×576, `xmessage -title "PUBG XWayland"`의 `_NET_WM_PID` 부재를 테스트가 확인): 녹화 ignored `real_xwayland_window_without_pid` **1 passed / 0 failed** — `window=0x400020`, `pid_property=false`, `ready_ms=549`, MP4 `201,551 B`/`6.000 s`/H.264 `1280×560` `180 frames`/`6 segments`, 4fps 샘플 24프레임 평균 luma `245.50`; 이벤트 ignored `real_xwayland_event_target_without_pid` **1 passed / 0 failed** — `window_id=0x400020`, `ready_ms=550`. 이미지 직접 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **134 passed / 0 failed / 18 ignored** (5.31 s), `cargo build --features custom-protocol` 성공(15.37 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 전 `/proc/pressure/io` avg10 최대 `15.54`·활성 대형 빌드 0을 확인했다.
- 한계: 추출한 Xwayland 24.1.6 + sway headless에서 `_NET_WM_PID`가 없는 X11 클라이언트만 실측했다. 제목이 중복되는 창, Xorg 등 데스크톱 X11 서버, GNOME/KDE 포털 Wayland, 실제 PUBG/Proton/BattlEye Wayland 경기·게임 FPS는 미검증이다.

### 3.13 XWayland 중복 제목 창의 WM_CLASS 인스턴스/클래스 판별

증거: `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-dup-title/{probe-1798363446/{tree.json,xprop.txt,client-list.txt},run-1798363892/{record-test.log,event-test.log,ffprobe.json,xwayland-dup.mp4,sway.log,sway.conf},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,probe.sh,run_measure.sh}`

- 발견: 3.12의 제목 기반 XWayland 연결은 같은 제목의 X11 창이 둘 이상이면 후보를 포기해 8초를 기다린 뒤 Wayland 출력 전체 캡처로 폴백했다. sway는 XWayland view마다 `window_properties.class/instance`(X11 `WM_CLASS`)를 제공하고, X11 창의 `WM_CLASS`도 `_NET_WM_PID` 없이 읽을 수 있다.
- 수정: `wayland_capture::sway_view_in_tree`가 `window_properties.class/instance`를 함께 반환하고, `xreplay::window_by_match`가 제목 일치 후보를 `(instance+class) → instance → class → 제목 단독` 우선순위로 좁혀 유일할 때만 창을 선택한다(대소문자 무시). `xreplay::select_backend`와 `pubg_events::select_linux_target`이 같은 판별을 공유하며, 유일 후보가 없으면 기존 Wayland 폴백을 유지한다. `split_wm_class` 파싱 단위 테스트도 추가했다.
- 실측(Debian `xwayland` 24.1.6 + sway 1.10.1 headless, 제목 `PUBG Duplicate`를 공유하고 `-name`이 `fullmoon-decoy`/`fullmoon-target`으로 다른 `xmessage` 2개, 둘 다 `_NET_WM_PID` 없음·`_NET_CLIENT_LIST` 제목 중복 2건 확인): 녹화 ignored `real_xwayland_duplicate_title_window` **1 passed / 0 failed**(7.40 s) — `window=0x600020`·`class=fullmoon-target`·`ready_ms=553`, MP4 `201,809 B`/`6.000 s`/H.264 `1280×560` `180 frames`/`6 segments`, 4fps 24프레임 평균 luma `245.44`; 이벤트 ignored `real_xwayland_duplicate_title_event_target` **1 passed / 0 failed**(0.55 s) — `window_id=0x600020`·`class=fullmoon-target`·`ready_ms=551`. 이미지 직접 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 20 ignored** (5.23 s), `cargo build --features custom-protocol` 성공(17.29 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 전 `/proc/pressure/io` avg10 최대 `12.57`·활성 대형 빌드 0을 확인했다.
- 한계: 제목·클래스·인스턴스가 모두 같은 X11 창이 2개 이상이면 여전히 안전하게 포기하고 Wayland로 폴백한다. Xorg 등 데스크톱 X11 서버, GNOME/KDE 포털 Wayland, 실제 PUBG/Proton/BattlEye Wayland 경기·게임 FPS는 미검증이다.

### 3.14 Wayland 출력 모드 변경 중 녹화·이벤트 감지 연속성

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-resize/{probe-1798364376/...,run-1798364730/{record-test.log,event-test.log,ffprobe.json,wayland-resize.mp4,sway.log,sway.conf,outputs.json},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,start_sway_resize.sh,run_measure.sh}`

- 발견: `record_wayland`는 `frame.info`가 바뀌면 `Err("Wayland output changed during capture")`로 종료해 세션이 재시작(2초 지연, `xreplay::clear()`로 RAM 리플레이 버퍼 소실)됐고, `pubg_events::run_wayland_target`도 재연결한 프레임 크기가 최초 출력 크기와 다르면 오류로 종료됐다. `pubg_events::run`은 한 번 시작한 태스크가 끝나면 재시작되지 않아 출력 모드 변경 시 이벤트 감지가 영구 중단됐다.
- 수정: `record_wayland`가 출력 크기 변경을 감지하면 같은 `WaylandCapture`와 RAM GOP 버퍼를 유지한 채 ffmpeg 인코더만 새 `WxH`로 재기동하고 구간 수집을 이어간다. `run_wayland_target`은 최초 크기와 비교해 종료하는 대신 매 재연결 시 새 `FrameInfo`로 `CaptureTarget` 인자를 다시 만든다.
- 실측(sway 1.10.1 headless 1출력 `HEADLESS-1`, `weston-simple-shm`, `swaymsg -- output HEADLESS-1 mode --custom 800x600`로 1024×576→800×600 런타임 변경): 녹화 ignored `real_wayland_output_resize_keeps_recording` **1 passed / 0 failed**(7.04 s) — 리사이즈 전 `3 segments` → 후 `6 segments`·캡처 태스크 생존, MP4 `834,275 B`/`5.300 s`/H.264 `1280×720` `159 frames`, 4fps 21프레임 평균 luma `85.09`, 로그 `Wayland output changed; reopening the encoder at the new size`; 이벤트 ignored `real_wayland_output_resize_keeps_event_detection` **1 passed / 0 failed**(4.59 s) — `alive_after_resize=true`. 이미지 직접 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 22 ignored** (5.21 s), `cargo build --features custom-protocol` 성공(16.63 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 전 `/proc/pressure/io` avg10 최대 `5.60`·활성 대형 빌드 0을 확인했다.
- 한계: sway headless의 출력 모드 변경만 실측했다. 실제 PUBG 전체화면↔창모드 전환·HDR/색공간/스케일 변경, 출력 제거·재연결, GNOME/KDE 포털 Wayland, 실제 PUBG/Proton/BattlEye Wayland 경기·게임 FPS는 미검증이다.

### 3.15 X11 창 크기 변경 중 녹화·이벤트 감지 연속성

증거: `/mnt/ssd120/evidence/fullmoon-pubg/x11-window-resize/{probe-1798367097/...,probe2-1798367211/...,probe3-1798367339/...,run-1798367776/{record-test.log,event-test.log,ffprobe.json,x11-resize.mp4,sway.log,sway.conf,outputs.json},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,probe.sh,probe2.sh,probe3.sh,run_measure.sh}`

- 발견: ffmpeg x11grab `-window_id`는 시작 시점의 창 크기를 고정한다. XWayland `xmessage`에서 창을 396×173→596×273으로 키우자 오류 없이 옛 396×173 영역만 계속 캡처(오른쪽/아래 잘림)했고, 200×100으로 줄이자 `Cannot get the image data`(X_GetImage) 오류와 함께 `Error during demuxing: Permission denied`로 ffmpeg가 종료됐다. `record_x11`은 세션 재시작(2초 지연·RAM 버퍼 소실), `run_screen_target`은 성장 시 잘린 프레임을 계속 분석하는 상태였다.
- 수정: `xreplay::window_size`가 X11 `GetGeometry`로 창 크기를 읽고 `wait_window_size_change`가 250ms 간격으로 변화를 감지한다. `record_x11`은 창 크기가 바뀌면 같은 스크래치 디렉터리·RAM GOP 버퍼를 유지한 채 ffmpeg 인코더만 새 창 크기로 재기동하고(200ms 디바운스), `pubg_events::run_screen_target`은 리사이즈 감지 시 프레임 리더를 재기동해 잘린 프레임 분석을 피한다. 축소로 ffmpeg가 스스로 종료된 경우에도 새 크기로 재기동한다.
- 실측(XWayland 24.1.6 + sway 1.10.1 headless, `_NET_WM_PID` 없는 `xmessage` 제목 `PUBG Resize`, 창 실측 396×173→596×273): 녹화 ignored `real_x11_window_resize_keeps_recording` **1 passed / 0 failed**(10.31 s) — `3→6 segments`·캡처 태스크 생존, MP4 `193,894 B`/`6.000 s`/H.264 `1280×560` `180 frames`, 프레임 크기 분포 `1280×560` 90 + `1280×586` 90(리사이즈 전후 2개 기하), 4fps 24프레임 평균 luma `247.22`; 이벤트 ignored `real_x11_window_resize_keeps_event_detection` **1 passed / 0 failed**(9.17 s) — `restarts=1`·`alive_grow=true`·`alive_shrink=true`·`window=0x400020`. 이미지 직접 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 24 ignored** (5.24 s), `cargo build --features custom-protocol` 성공(19.76 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 전 `/proc/pressure/io` avg10 최대 `18.80`·활성 대형 빌드 0을 확인했다.
- 한계: XWayland의 `xmessage` 창 크기 변경만 실측했다. Xorg 실서버, 드래그 중 연속 리사이즈 빈도, 창 최소화/복원, 실제 PUBG 전체화면↔창모드 전환은 미검증이다.

### 3.16 X11 창 unmap/remap(최소화·숨김) 중 녹화·이벤트 감지 연속성

증거: `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-hidden/{probe-1798369899/...,probe2-1798369964/...,run-1798370992/{record-test.log,event-test.log,ffprobe.json,x11-unmap.mp4,sway.log,sway.conf,outputs.json},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,probe.sh,probe2.sh,run_measure.sh}`

- 발견: ffmpeg x11grab `-window_id`는 창이 `IsUnMapped`로 바뀌면 약 1초 뒤 `Cannot get the image data`(X_GetImage error_code:8)와 `Error during demuxing: Permission denied`로 종료됐다. 기존 `record_x11`은 이 종료를 세션 종료로 처리해 2초 지연·RAM GOP 버퍼 소실을 일으켰고, `pubg_events::run_screen_target`은 리더 종료를 실패로 5회 누적하면 이벤트 감지를 멈췄다. `GetGeometry`는 unmap 상태에서도 크기를 반환하므로 기존 크기 비교만으로는 감지되지 않았다.
- 수정: `xreplay::window_state`가 `GetGeometry`와 `GetWindowAttributes`의 `map_state == MapState::VIEWABLE`을 함께 조회하고, `wait_window_state_change`가 250ms 간격으로 크기·매핑 변화를 감지한다. `record_x11`은 창이 unviewable이면 ffmpeg만 종료하고 같은 스크래치 디렉터리·RAM GOP 버퍼를 유지한 채 viewable 복귀를 기다린 뒤 인코더를 재기동한다. `pubg_events::run_screen_target`은 unmap/remap 및 크기 변경 시 실패 카운트 없이 프레임 리더를 재기동한다.
- 실측(XWayland 24.1.6 + sway 1.10.1 headless, `_NET_WM_PID` 없는 `xmessage` 제목 `PUBG Unmap`, `xdotool windowunmap`→1200ms 대기→`windowmap`): 녹화 ignored `real_x11_window_unmap_resume_keeps_recording` **1 passed / 0 failed**(8.40 s) — `before_segments=3`→`after_segments=6`, `alive_unmapped=true`·`alive_remapped=true`, `viewable_before=true`·`viewable_unmapped=true`·`viewable_remapped=true`, MP4 `206,237 B`/`5.366667 s`/H.264 `1280×560` `161 frames`, 4fps 21프레임 평균 luma `245.50`; 이벤트 ignored `real_x11_window_unmap_keeps_event_detection` **1 passed / 0 failed**(8.26 s) — `alive_unmapped=true`·`alive_remapped=true`·`restarts=1`·`window=0x400020`. 이미지 직접 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 26 ignored** (5.25 s), `cargo build --features custom-protocol` 성공(16.96 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 전 `/proc/pressure/io` avg10 최대 `17.30`·활성 대형 빌드 0을 확인했고, 잔류 sway/Xwayland/xmessage/ffmpeg 0건을 확인했다.
- 한계: XWayland에서 `xdotool`로 직접 unmap/remap한 단계만 실측했다. 실제 창관리자 최소화 버튼·작업 공간 전환, Xorg 실서버, 실제 PUBG/Proton/BattlEye의 최소화·복원·전체화면↔창모드 전환은 미검증이다.

### 3.17 Wayland 출력 disable/enable 중 녹화·이벤트 감지 연속성

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-output-reconnect/{probe-1798372540/...,probe2-1798372614/...,run-1798373209/{probe.out,client.log,sway.log},run-1798373696/{record-test.log,event-test.log,ffprobe.json,wayland-disable.mp4,sway.log,sway.conf,outputs.json},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,start_sway_reconnect.sh,run_measure.sh}`

- 발견: Wayland 출력을 `swaymsg -- output HEADLESS-1 disable`로 끄면 기존 `WaylandCapture`의 wlr-screencopy 연결이 `failed_before_copy`/`Wayland screen copy failed`로 무효화되고, 출력을 다시 켜도 같은 연결은 계속 실패했다. 기존 `record_wayland`는 이 오류를 세션 종료로 전파해 2초 지연·`xreplay::clear()`로 RAM GOP 버퍼를 잃었고, `pubg_events::run_wayland_target`은 캡처 실패를 5회 누적하면 이벤트 감지를 멈췄다.
- 수정: `wayland_capture::WaylandCapture::connect_and_capture`가 복귀한 출력에 새 screencopy 연결을 열고 첫 프레임을 확보한다. `xreplay::reconnect_wayland`는 200ms→1s 백오프로 새 연결을 재시도하고, `record_wayland`는 출력 소실 시 기존 연결을 버리되 스크래치 디렉터리·RAM GOP 버퍼를 유지한 채 ffmpeg 인코더만 재기동한다. `run_wayland_target`은 출력 소실/크기 변경을 실패 카운트로 소비하지 않고 새 연결과 `FrameInfo`로 프레임 리더를 재기동하며, 테스트용 재연결 횟수를 기록한다.
- 실측(sway 1.10.1 headless 1출력 `HEADLESS-1`, `weston-simple-shm`, `disable`→3500ms→`enable`): 녹화 ignored `real_wayland_output_disable_resume_keeps_recording` **1 passed / 0 failed**(11.43 s) — `before_segments=3`→`after_segments=6`, `alive_disabled=true`·`alive_resumed=true`, MP4 `1,407,511 B`/`5.266667 s`/H.264 `1280×720` `158 frames`, 4fps 21프레임 평균 luma `86.37`; 이벤트 ignored `real_wayland_output_disable_keeps_event_detection` **1 passed / 0 failed**(5.92 s) — `alive_disabled=true`·`alive_resumed=true`·`restarts=1`·`output=HEADLESS-1`. 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 28 ignored** (5.53 s), `cargo build --features custom-protocol` 성공(16.93 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 전 `/proc/pressure/io` avg10 최대 `9.34`·활성 대형 빌드 0을 확인했고, 잔류 sway/Xwayland/weston-simple-shm/ffmpeg 0건을 확인했다.
- 한계: sway headless 단일 출력의 3.5초 disable/enable만 실측했다. 실제 모니터 분리·재연결, 출력 소실 중 다른 출력으로의 창 이동, GNOME/KDE 포털 Wayland, 실제 PUBG/Proton/BattlEye Wayland 경기·게임 FPS는 미검증이다.

### 3.18 X11 창 destroy/recreate 중 녹화·이벤트 감지 연속성

증거: `/mnt/ssd120/evidence/fullmoon-pubg/x11-window-recreate/{helper/main.c,start_sway_recreate.sh,run_measure.sh,gate.log,cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,run-1798375171/{record-test.log,event-test.log,ffprobe.json,x11-recreate.mp4,sway.log,sway.conf,outputs.json,window-id.txt}}`

- 발견: X11 게임이 표시 모드를 바꾸거나 창을 재생성하면 기존 최상위 창이 destroy된 뒤 200ms 정도의 공백 후 새 XID로 다시 생성된다. 기존 `record_x11`은 `window_state`가 `None`이 되는 순간 `window capture ended`로 세션을 종료해 스크래치·RAM GOP 버퍼를 잃었고, `pubg_events::run_screen_target`은 `screen event target disappeared`로 이벤트 감지를 멈추거나 종료 실패를 누적했다.
- 수정: `xreplay::resolve_window(pid, kind)`가 같은 PID의 창을 다시 찾고(`_NET_WM_PID` 우선), Wayland 혼합 세션에서는 sway의 XWayland view 제목과 `WM_CLASS` 인스턴스/클래스 유일 매칭으로 폴백한다. `record_x11`은 창 소실 시 같은 스크래치 디렉터리와 RAM GOP 버퍼를 유지한 채 250ms 간격으로 새 창을 기다려 ffmpeg 인코더만 재기동한다. `pubg_events::run_screen_target`은 `CaptureTarget::X11.window_id`를 새 창으로 갱신하고 실패 카운트 없이 프레임 리더를 재기동하며, 테스트용 교체 횟수·마지막 창 ID를 기록한다.
- 실측(XWayland 24.1.6 + sway 1.10.1 headless, `_NET_WM_PID`·제목 `PUBG Recreate`·`WM_CLASS` `fullmoon-recreate/fullmoon-target`을 게시하는 helper가 SIGUSR1 시 기존 창 destroy→200ms→새 창 생성): 녹화 ignored `real_x11_window_recreate_resume_keeps_recording` **1 passed / 0 failed**(15.17 s) — `before_segments=3`→`after_segments=6`, `window_before=0x400001`→`window_after=0x400004`, MP4 `203,986 B`/`6.000000 s`/H.264 `1280×720` `180 frames`, 4fps 24프레임 평균 luma `86.77`; 이벤트 ignored `real_x11_window_recreate_keeps_event_detection` **1 passed / 0 failed**(6.58 s) — `window_before=0x400001`→`window_after=0x400005`, `replacements=1`·`restarts=1`·`alive_after=true`. 이미지 직접 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 30 ignored** (5.46 s), `cargo build --features custom-protocol` 성공(16.29 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 전 `/proc/pressure/io` avg10 최대 `17.03`·활성 대형 빌드 0을 확인했고, 잔류 sway/Xwayland/x11-window-recreate/ffmpeg 0건을 확인했다.
- 한계: XWayland headless에서 `_NET_WM_PID`와 제목·WM_CLASS를 게시하는 단일 helper 창의 destroy/recreate만 실측했다. `_NET_WM_PID` 없는 창의 재생성은 이번 실측에서 직접 실행하지 않았고 3.12/3.13의 제목+`WM_CLASS` 매칭 경로를 재사용한다. Xorg 실서버, 동일 PID의 다중 창 동시 존재, 실제 PUBG/Proton/BattlEye 전체화면↔창모드·해상도 변경 중 창 재생성은 미검증이다.

### 3.19 Wayland 출력 간 창 이동 중 녹화·이벤트 감지 연속성

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-output-move/{gate.sh,start_sway_move.sh,run_measure.sh,gate.log,cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,run-1798376542/{record-test.log,event-test.log,ffprobe.json,wayland-move.mp4,sway.log,sway.conf,outputs.json,wayland-info.txt}}`

- 발견: Wayland 게임 창이 캡처 중 다른 출력으로 이동해도 기존 `WaylandCapture`는 이전 출력의 wlr-screencopy 연결을 계속 사용해 녹화와 이벤트 감지가 잘못된 화면을 분석했다. `sway_view_for_pid`로 현재 출력을 조회할 수 있었지만 `record_wayland`/`run_wayland_target`은 캡처 세션 중 출력 일치 여부를 재확인하지 않았다.
- 수정: `WaylandCapture::output_matches_pid(pid)`가 sway IPC로 PID view의 현재 출력을 조회해 캡처 출력명과 비교하고, 출력명이 없거나 sway 조회가 불가능하면 기존 첫 출력 폴백을 유지한다. `record_wayland`와 `run_wayland_target`은 1초마다 이를 확인해 불일치 시 각각 RAM GOP 버퍼를 유지한 ffmpeg 인코더 재기동 / 실패 카운트 없는 프레임 리더 재기동으로 새 출력 연결을 다시 연다.
- 실측(sway 1.10.1 headless 2출력 `HEADLESS-1` `#c02020`/`HEADLESS-2` `#2020c0`, `weston-simple-shm`를 `HEADLESS-1`→`HEADLESS-2`로 `swaymsg move container to output`): 녹화 ignored `real_wayland_output_move_keeps_recording` **1 passed / 0 failed**(7.11 s) — `before_segments=3`→`after_segments=6`, 캡처 출력 `HEADLESS-1`→`HEADLESS-2`, MP4 `703,719 B`/`5.066667 s`/H.264 `1280×720` `152 frames`, 디코딩 배경 RGB `190,32,31`→`31,31,190` (`samples=5`); 이벤트 ignored `real_wayland_output_move_keeps_event_detection` **1 passed / 0 failed**(3.57 s) — `restarts=1`·`alive_after=true`. 이미지 직접 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 32 ignored** (5.23 s), `cargo build --features custom-protocol` 성공(15.06 s), Node 22 `npm test` **58 passed / 0 failed**. 전 단계 pressure io avg10 최대 `3.08`·활성 대형 빌드 0, 잔류 sway/Xwayland/weston-simple-shm/ffmpeg 0건을 확인했다.
- 한계: sway headless 2출력 사이의 단일 Wayland 클라이언트 이동만 실측했다. 1초 폴링 지연 동안 이전 출력을 잠시 기록할 수 있고, 물리 출력 hotplug·다중 창/PIP·GNOME/KDE 포털 Wayland·실제 PUBG/Proton/BattlEye Wayland 경기·게임 FPS는 미검증이다.

### 3.20 X11 동일 PID 다중 창 중 게임 메인 창 선택

증거: `/mnt/ssd120/evidence/fullmoon-pubg/x11-multi-window/{helper/main.c,start_sway_multi.sh,run_measure.sh,gate.log,pre-fix-cargo-no-run.log,pre-fix-1798378198/test.log,cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,run-1798378520/{record-test.log,event-test.log,ffprobe.json,x11-multi.mp4,sway.log,sway.conf,outputs.json,ids.txt}}`

- 발견: `xreplay::window_for`가 `_NET_CLIENT_LIST`를 순회하며 PID 소유의 첫 번째 게임 매칭 창을 즉시 반환했다. XWayland/sway에서 같은 PID가 636×333 메인 창(`0x400001`) 뒤에 116×53 오버레이 창(`0x400002`)을 추가로 만들자 `_NET_CLIENT_LIST`에서 최신 오버레이가 먼저 나와 pre-fix ignored 테스트가 `selected=0x400002`로 실패했다(0.31 s). 녹화와 이벤트 감지 모두 작은 오버레이를 대상으로 선택할 수 있었다.
- 수정: `xreplay::window_for`가 PID 소유 창의 `GetGeometry` 면적과 `MapState::VIEWABLE`을 수집하고, 게임 매칭 창 중 면적 최대 → viewable → 낮은 XID 순으로 결정적으로 선택한다. PUBG는 게임 매칭 창이 없을 때만 PID 소유 창 fallback을 쓰되 같은 기준으로 최대 창을 고른다. 녹화와 이벤트 타깃 선택이 공유하는 `xreplay_window` 경로가 모두 이 선택을 사용한다.
- 실측(XWayland 24.1.6 + sway 1.10.1 headless, helper가 636×333 파랑 `#2020c0` 메인 창 생성 후 250ms 뒤 116×53 빨강 `#c02020` 오버레이 창 생성, 둘 다 동일 PID·제목 `PUBG Main`/`PUBG Overlay`·`WM_CLASS` `fullmoon-multi/fullmoon-target`): 녹화 ignored `real_x11_multi_window_records_main` **1 passed / 0 failed**(4.12 s) — `selected=0x400001`(overlay `0x400002`:116×53, main `0x400001`:636×333), `segments=3`, MP4 `127,216 B`/`3.003000 s`/H.264 `1280×670` `90 frames`, 디코딩 배경 RGB `30,31,190`(파랑); 이벤트 ignored `real_x11_multi_window_event_targets_main` **1 passed / 0 failed**(2.48 s) — `target=0x400001`·`restarts=0`·`alive_after=true`. 이미지 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **136 passed / 0 failed / 34 ignored** (6.31 s), `cargo build --features custom-protocol` 성공(21.60 s), Node 22 `npm test` **58 passed / 0 failed**. 전 단계 pressure io avg10 최대 `9.24`·활성 대형 빌드 0, 잔류 sway/Xwayland/x11-multi-window/ffmpeg 0건을 확인했다.
- 한계: XWayland headless의 같은 PID X11 창 2개 경계만 실측했다. 실제 PUBG/Proton/BattlEye의 오버레이·런처·숨김 창 조합, 다중 모니터/DPI 스케일 차이, Xorg 실서버, Minecraft JVM 다중 창은 미검증이며, Wayland 네이티브 다중 창은 3.21에서 2창 출력 선택을 실측했고 실제 PIP 조합은 미검증이다.

### 3.21 Wayland 네이티브 동일 PID 다중 창 중 메인 창 출력 선택

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-multi-window/{helper/main.c,helper/xdg-shell-protocol.c,start_sway_multi.sh,run_measure.sh,gate.log,pre-fix-cargo-no-run.log,pre-fix-1798380368/test.log,cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,run-1798380587/{record-test.log,event-test.log,ffprobe.json,wayland-multi.mp4,sway.log,sway.conf,outputs.json,ready.txt}}`

- 발견: `wayland_capture::find_view_for_pid`가 sway 트리를 선순위로 순회하다 PID 소유의 첫 번째 visible view를 반환했다. 2출력 sway에서 한 PID가 `HEADLESS-2`에 120×80 오버레이, `HEADLESS-1`에 640×360 메인을 띄우자 pre-fix ignored 테스트가 `selected_output=HEADLESS-2`(오버레이 area 9600)로 실패했다(0.34 s). 녹화와 이벤트 감지 모두 작은 오버레이의 출력을 캡처할 수 있었다.
- 수정: `collect_views_for_pid`가 PID의 모든 visible view와 `rect.width×rect.height`·sway node id를 수집하고, `best_view`가 최대 면적→낮은 node id 순으로 결정적으로 선택한다. visible view가 없을 때만 기존 invisible fallback을 사용한다. `sway_view_for_pid`·`output_for_pid`·`WaylandCapture::connect_for_pid`·`output_matches_pid`가 모두 이 선택을 공유한다.
- 실측(sway 1.10.1 headless 2출력, `HEADLESS-1` 파랑 `#2020c0`·`HEADLESS-2` 빨강 `#c02020`, helper가 640×360 `PUBG Main`과 120×80 `PUBG Overlay` xdg_toplevel을 같은 PID로 생성): 녹화 ignored `real_wayland_multi_window_records_main` **1 passed / 0 failed**(4.67 s) — `selected_output=HEADLESS-1`(overlay `HEADLESS-2`: area 9600, main `HEADLESS-1`: area 230400), `segments=3`, MP4 `88,761 B`/`3.000000 s`/H.264 `1280×720` `90 frames`, 디코딩 배경 RGB `31,31,190`(파랑); 이벤트 ignored `real_wayland_multi_window_event_targets_main` **1 passed / 0 failed**(1.83 s) — `selected_output=HEADLESS-1`·`restarts=0`·`alive_after=true`. 이미지 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **137 passed / 0 failed / 36 ignored** (5.62 s), `cargo build --features custom-protocol` 성공(19.70 s), Node 22 `npm test` **58 passed / 0 failed**. 전 단계 pressure io avg10 최대 `15.82`·활성 대형 빌드 0, 잔류 sway/Xwayland/wayland-multi-window/ffmpeg 0건을 확인했다.
- 한계: sway headless 2출력의 xdg_toplevel 2창 경계만 실측했다. 실제 PUBG/Proton/BattlEye Wayland의 PIP·오버레이·숨김 창 조합, 다중 모니터 스케일/회전, GNOME/KDE 포털 Wayland, 게임 FPS는 미검증이다.

### 3.22 Wayland 캡처 중 Linux 기본 출력 sink 전환

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-audio-sink-switch/{run_capture.sh,run_measure.sh,gate.sh,analyze_capture.py,gate.log,cargo-test.log,cargo-build.log,npm-test.log,pre-fix-cargo-no-run.log,post-fix-cargo-no-run.log,pre-fix/run-1798387437/{test.log,analysis.json,audio-capture.mp4},post-fix/run-1798387571/{test.log,analysis.json,audio-capture.mp4}}`

- 발견: `record_wayland`는 sink 변경 시 RAM GOP와 scratch를 유지했지만 `WaylandPumpExit::Stopped`가 `WaylandCapture`를 반환하지 않아 캡처 연결을 폐기하고 200ms 백오프의 `reconnect_wayland` 경로로 재연결했다. 또한 ffmpeg 종료 중 pump의 pipe write가 오류를 내면 `stop_worker`가 설정된 상태여도 `Wayland video pipe` 오류로 전체 녹화를 실패시킬 수 있었다.
- 수정: `WaylandPumpExit::Stopped(WaylandCapture)`로 중지 시에도 연결을 반환해 sink 변경 뒤 `next_capture`로 재사용하고, stop 중 write 오류를 정상 중지로 처리한다. 테스트 전용 `WAYLAND_CAPTURE_CONNECTS` 카운터로 sink 변경 후 캡처 연결 수 1을 검증한다.
- 실측(sway 1.10.1 headless 1출력 `HEADLESS-1`, PipeWire 1.4.2 + WirePlumber, null sink `fma`→`fmb`, 440Hz, XWayland 비활성): ignored `real_wayland_audio_capture_follows_default_sink_change` **1 passed / 0 failed**(10.88 s) — `initial_sink=fma next_sink=fmb idle_segments=2 segments=5 connections=1`, MP4 `1,366,931 B`/`5.003646 s`/H.264 `1280×720` `150 frames`, AAC 48 kHz 2ch RMS `2648.3`/`-21.85 dBFS`·`440 Hz`·loud `17`/silent `3`·AV delta `0.0094 s`, 로그 `Pulse default sink changed; reopening the encoder`. 수정 전 동일 end-to-end 실행은 `1,338,108 B`/`5.002854 s`·RMS `2701.8`(10.90 s, 1 passed)로 캡처 자체는 동작했으나 sink 변경 뒤 캡처 연결을 재생성하는 경로를 탔고, 수정 후 `connections=1`을 실측했다. 이미지 열람 없이 ffprobe·오디오/픽셀 통계만 사용했다.
- 게이트: `cargo test` **137 passed / 0 failed / 38 ignored**(5.26 s), `cargo build --features custom-protocol` 성공(16.36 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 pressure io avg10 `4.87/5.25/4.66/2.98/15.99`·활성 대형 빌드 0, 잔류 sway/PipeWire/WirePlumber/weston-simple-shm/ffmpeg 0건을 확인했다.
- 한계: sway headless 1출력 + 격리 PipeWire null sink에서 XWayland 비활성 Wayland 클라이언트만 실측했다. Wayland 세션의 실제 PUBG/Proton/BattlEye, 물리 장치 교체·Bluetooth·WirePlumber 정책, 다중 출력/창 이동과 sink 전환 동시 발생, GNOME/KDE 포털 Wayland는 미검증이다. 1초 폴링 지연 동안 수 초 이내 구간이 손실될 수 있다.

### 3.23 Linux 오디오 기본 sink 변경 이벤트 반응

증거: `/mnt/ssd120/evidence/fullmoon-pubg/audio-sink-event-latency/{run_probe.sh,run_measure.sh,gate.sh,gate.log,cargo-test.log,cargo-build.log,npm-test.log,pre-fix-pipewire/run-1798390543/test.log,post-fix-pipewire/run-1798390592/test.log,post-fix-pulse/run-1798390621/test.log,post-fix-e2e/run-1798390635/{test.log,analysis.json,audio-capture.mp4}}`

- 발견: `AudioMonitor::wait_for_change`가 1초 sleep 폴링만 사용해 기본 sink 전환 후 최대 1초 동안 이전 monitor를 계속 녹음했다. pre-fix ignored `real_linux_audio_monitor_reacts_to_default_sink_change`가 PipeWire 1.4.2 + WirePlumber `fma`→`fmb`에서 `switch_to_wake_ms=988`·`wait_total_ms=1040`으로 **0 passed / 1 failed**(2.63 s)였다.
- 수정: `AudioMonitor::discover`에서 `pactl subscribe` 이벤트 스트림을 유지하고, `wait_for_change`가 서버 이벤트 수신 시 즉시 `current_pulse_monitor()`를 재조회한다. `pactl subscribe`를 사용할 수 없는 서버는 기존 1초 폴백을 유지한다.
- 실측: post-fix ignored **1 passed / 0 failed** — PipeWire 1.4.2 + WirePlumber 0.45 s·PulseAudio 15 0.48 s, 두 서버 모두 `switch_to_wake_ms=24`·`wait_total_ms=275`·`device=fmb.monitor`. end-to-end Wayland 회귀 `real_wayland_audio_capture_follows_default_sink_change` **1 passed / 0 failed**(13.34 s) — `connections=1`, MP4 `1,299,596 B`/`5.009833 s`/H.264 `1280×720` `150 frames`, AAC 48 kHz 2ch RMS `2214.9`/`-23.40 dBFS`·`440 Hz`·AV delta `0.0018 s`. 이미지 열람 없이 ffprobe·오디오/픽셀 통계만 사용했다.
- 게이트: `cargo test` **137 passed / 0 failed / 39 ignored**(5.69 s), `cargo build --features custom-protocol` 성공(30.61 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 pressure io avg10 `5.69/11.71/10.85/10.27/5.89`·활성 대형 빌드 0, 잔류 PipeWire/WirePlumber/PulseAudio/pactl subscribe/sway/weston-simple-shm/ffmpeg 0건을 확인했다.
- 한계: 격리 PipeWire/PulseAudio null sink의 단일 전환만 실측했다. 실제 PUBG/Proton/BattlEye, 물리 장치 교체·Bluetooth·WirePlumber 정책, `pactl subscribe` 이벤트가 없는 서버의 1초 폴백 지연, 다중 출력/창 이동과 sink 전환 동시 발생, Windows/macOS는 미검증이다.

### 3.24 Linux 오디오 기본 sink 제거·동명 재생성 복구

증거: `/mnt/ssd120/evidence/fullmoon-pubg/linux-audio-sink-recreate/{run_probe.sh,gate.sh,cargo-no-run-pre.log,cargo-no-run-post.log,cargo-test.log,cargo-build.log,npm-test.log,pre-fix-pulse/run-1798392962/{test.log,analysis.json,audio-capture.mp4},pre-fix-pulse/run-1798393044/{test.log,analysis.json,audio-capture.mp4},post-fix-pipewire/run-1798393556/{test.log,analysis.json,audio-capture.mp4},post-fix-pulse/run-1798393578/{test.log,analysis.json,audio-capture.mp4},regression-monitor-pipewire/run-1798393651/test.log,regression-monitor-pulse/run-1798393676/test.log}`

- 발견: 기본 sink가 사라지면 PulseAudio `pactl info`의 `Default Sink: (null)`을 `usable_sink`가 유효 sink로 통과시켜 `(null).monitor`로 ffmpeg를 재기동하려 했고, pre-fix 실행에서 `[in#1/pulse] Error during demuxing: Generic error in an external library`가 발생했다(MP4 `92,791 B`/`5.033875 s`/H.264 `1280×640` `150 frames`·AAC RMS `2692.5`·`440 Hz` — 다음 sink에서 우연히 회복). `(null)`을 거부한 뒤에도 이름만 비교하는 `wait_for_change`는 같은 이름으로 재생성된 sink를 변경으로 보지 않아 무음이 지속됐다. 이름-only pre-fix ignored `real_linux_audio_capture_resumes_after_default_sink_recreate` **0 passed / 1 failed**(17.76 s), MP4 `28,748 B`/`5.000 s`/H.264 `1280×640` `150 frames`, AAC `0.256 s`·RMS `0.0`·무음 `2/2`·`440 Hz` 미검출.
- 수정: `usable_sink`가 `(null)`을 거부하고 `current_pulse_monitor_identity`가 `pactl list short sinks`의 sink index를 함께 추적한다. `wait_for_change`는 이름·index 변경 시 즉시 반환하고, 기본 sink가 없는 순간에도 반환해 RAM GOP/scratch를 유지한 채 영상 전용으로 재기동하며, 같은 이름 sink가 나타나면 오디오를 재연결한다. `short_sink_listing_tracks_the_default_sink_index`·`pulse_info_fallback_finds_the_default_sink` 단위 테스트와 ignored E2E를 추가했다.
- 실측(PipeWire 1.4.2 + WirePlumber 0.5.8 / PulseAudio 17.0, Xvfb X11 + 레포 밖 `x11-window-recreate` helper, null sink `fma` 제거→동명 재생성, 440 Hz): PipeWire **1 passed / 0 failed**(9.85 s), `initial_index=52`→`recreated_index=313`, `idle_segments=2`→`segments=5`, MP4 `95,200 B`/`5.025167 s`/H.264 `1280×640` `150 frames`, AAC 48 kHz 2ch RMS `2520.0`/`-22.28 dBFS`·peak `5008`/`-16.32 dBFS`·`440 Hz`·AV delta `0.0252 s`; PulseAudio **1 passed / 0 failed**(12.48 s), `initial_index=0`→`recreated_index=1`, MP4 `95,828 B`/`5.034979 s`/H.264 `1280×640` `150 frames`, AAC 48 kHz 2ch RMS `2764.8`/`-21.48 dBFS`·peak `4297`/`-17.65 dBFS`·`440 Hz`·AV delta `0.035 s`; 두 서버 모두 `alive_after=true`. 이미지 열람 없이 ffprobe·오디오/픽셀 통계만 사용했다.
- 회귀: `real_linux_audio_monitor_reacts_to_default_sink_change` **1 passed / 0 failed** — PipeWire `switch_to_wake_ms=46`·`wait_total_ms=297`, PulseAudio `20`·`270`, `device=fmb.monitor`.
- 게이트: `cargo test` **138 passed / 0 failed / 40 ignored**(5.27 s), `cargo build --features custom-protocol` 성공(22.62 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 pressure io avg10 최대 `12.21`·활성 대형 빌드 0, 잔류 PipeWire/WirePlumber/PulseAudio/pactl subscribe/Xvfb/xfwm4/ffmpeg 0·테스트 생성 `/dev/shm/fmrs-*` 0건을 확인했다.
- 한계: 격리 null sink를 같은 이름으로 재생성한 단일 서버 경계만 실측했다. 실제 PUBG/Proton/BattlEye, 물리 장치 교체·Bluetooth·WirePlumber 정책, 서버 재시작, 다중 출력/창 이동과 동시 발생, Windows/macOS는 미검증이다.

### 3.25 Linux 오디오 서버 재시작 후 이벤트 스트림 재연결

증거: `/mnt/ssd120/evidence/fullmoon-pubg/linux-audio-server-restart/{run_probe.sh,restart_pulse.sh,gate.sh,cargo-test.log,cargo-build.log,npm-test.log,pre-fix/run2/{test.log,probe.log},post-fix/run1/{test.log,probe.log},regression-monitor-pulse/probe.log,regression-monitor-pipewire/probe.log,regression-recreate-pulse/{probe.log,audio-capture.mp4}}`

- 발견: `pactl subscribe`가 PulseAudio 서버 재시작으로 EOF를 내면 `wait_for_pulse_event`가 `pending()`으로 영구 대기해 dead stream을 계속 보관했고, 이후 sink 전환 감지는 1초 폴링으로만 동작했다. `pactl subscribe` 시작 자체가 실패한 경우에도 영구 폴백이었다.
- 수정: `wait_for_pulse_event`가 EOF/읽기 오류 시 dead `PulseEventStream`을 버리고 `false`를 반환하며, `wait_for_change`가 이벤트 스트림이 없으면 200ms→1s 상한 백오프로 `pactl subscribe`를 재생성한다(성공 시 200ms로 초기화). 1초 폴백 폴링은 유지한다.
- 실측(격리 PulseAudio 17.0 서버 SIGKILL→재시작, null sink `fma`/`fmb` 재생성): pre-fix ignored `real_linux_audio_monitor_recovers_after_pulse_server_restart` **0 passed / 1 failed**(2.29 s) — `phase=down fallback_ms=756 fallback_wait_total_ms=1008`, `pactl subscribe was not re-established after the PulseAudio restart`. post-fix **1 passed / 0 failed**(2.15 s) — `fallback_ms=9`·`fallback_wait_total_ms=260`, `resync_wait_total_ms=1411 subscription_alive=true`, `switch_to_wake_ms=17`·`wait_total_ms=268`·`device=fmb.monitor`.
- 회귀: `real_linux_audio_monitor_reacts_to_default_sink_change` PulseAudio `switch_to_wake_ms=18`·`wait_total_ms=270`, PipeWire `26`·`276`, `device=fmb.monitor`; `real_linux_audio_capture_resumes_after_default_sink_recreate` **1 passed / 0 failed**(11.79 s) — `initial_index=0`→`recreated_index=1`, `idle_segments=2`→`segments=5`, MP4 `91,065 B`, AAC RMS `2656.2`, `alive_after=true`.
- 게이트: `cargo test` **138 passed / 0 failed / 41 ignored**(5.27 s), `cargo build --features custom-protocol` 성공(15.51 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 pressure io avg10 최대 `7.69`·활성 대형 빌드 0, 잔류 PulseAudio/PipeWire/WirePlumber/pactl subscribe/Xvfb/xfwm4/ffmpeg 0.
- 한계: 격리 PulseAudio 단일 서버의 SIGKILL 재시작과 이벤트 스트림 재연결만 실측했다. 실제 PUBG/Proton/BattlEye, 물리 장치 교체·Bluetooth·WirePlumber 정책, PipeWire 서버 재시작, 다중 출력/창 이동과 동시 발생, Windows/macOS는 미검증이다. 서버가 내려간 동안과 재연결 전 1초 폴링 구간은 영상 전용으로 녹화된다.

### 3.26 X11 동일 PID 최소화 대형 창과 viewable 메인 창 선택

증거: `/mnt/ssd120/evidence/fullmoon-pubg/x11-hidden-multi-window/{run_probe.sh,helper/main.c,helper/x11-hidden-multi-window,gate.sh,cargo-test.log,cargo-build.log,npm-test.log,pre-fix/run1/{test.log,probe.log},post-fix/run1/{test.log,probe.log,hidden-multi.mp4},regression-xwayland-multi/run1/{test.log,x11-multi.mp4}}`

- 발견: `window_for`의 `preferred_window`가 면적을 viewability보다 먼저 비교해, 같은 PID의 큰 창이 최소화(비-viewable) 상태여도 `_NET_CLIENT_LIST`에 남아 있으면 viewable 메인 창 대신 선택되었다. 선택된 창이 비-viewable이면 `record_x11`이 그 창만 기다리며 녹화가 시작되지 않았다.
- 수정: `preferred_window`를 viewable 우선 → 면적 → 낮은 id 순으로 정렬한다. viewable 후보가 없을 때만 비-viewable 중 최대 면적을 고르는 기존 폴백은 유지한다. `recorder`/`pubg_events`가 공유하는 `window_for`/`resolve_window` 경로에 적용된다.
- 실측(Xvfb 1280×720 + xfwm4, 같은 PID X11 창 800×600 최소화 + 400×300 viewable, `_NET_CLIENT_LIST` 유지 확인): pre-fix ignored `real_x11_minimized_larger_window_records_viewable_main` **0 passed / 1 failed**(0.12 s) — `big=0x600001:800x600 main=0x600002:400x300 selected=0x600001`. post-fix **1 passed / 0 failed**(4.06 s) — `selected=0x600002`, `segments=3`, MP4 `81,324 B`, RGB `31,31,190`(파랑 메인).
- 회귀: `real_x11_multi_window_records_main`(XWayland 24.1.6 + sway headless, 두 창 모두 viewable) **1 passed / 0 failed**(4.69 s) — `overlay=0x400002:116x53 main=0x400001:636x333 selected=0x400001`, `segments=3`, MP4 `127,220 B`, RGB `30,31,190`.
- 게이트: `cargo test` **138 passed / 0 failed / 42 ignored**(6.60 s), `cargo build --features custom-protocol` 성공(28.08 s), Node 22 `npm test` **58 passed / 0 failed**. 각 단계 pressure io avg10 최대 `8.45`·활성 대형 빌드 0, 잔류 Xvfb/xfwm4/sway/Xwayland/helper/ffmpeg 0.
- 한계: Xvfb+xfwm4에서 같은 PID·`_NET_WM_PID` 보유 창의 최소화 경계만 실측했다. `_NET_WM_PID` 없는 XWayland 창은 제목+`WM_CLASS`(`window_by_match`) 경로이며 숨김 창 면적/가시성 정렬은 미검증이다. 실제 PUBG/Proton/BattlEye 오버레이·런처·숨김 창 조합, Xorg 실서버, 다중 모니터/DPI 차이는 미검증이다.

### 3.27 XWayland `_NET_WM_PID` 없는 중복 제목·클래스 창 viewable 우선 선택

증거: `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-pidless-hidden/{gate.sh,run_probe.sh,start_sway.sh,helper/main.c,helper/xwayland-pidless-hidden,pre-fix/run2/{test.log,probe.log,ids.txt,ready.txt,pressure-before.txt,pressure-after.txt,xvfb.log,xfwm4.log},post-fix/run2/{test.log,probe.log,ids.txt,ready.txt,pressure-before.txt,pressure-after.txt,xvfb.log,xfwm4.log,pidless-hidden.mp4},regression-dup-title/run1/{test.log,dup.mp4},cargo-test.log,cargo-build.log,npm-test.log}`

- 발견: `window_by_match`가 동일 제목·동일 `WM_CLASS` 후보가 2개 이상이면 유일 매칭이 아니라고 보고 `None`을 반환해 Wayland 전체 출력 캡처로 폴백했다. 큰 보조 창이 최소화되어도 `_NET_CLIENT_LIST`에 남아 있으면 viewable 메인 창을 찾지 못했다.
- 수정: `window_by_match`가 각 후보의 geometry 면적과 `MapState::VIEWABLE`을 수집해 `window_for`와 같은 `preferred_window`(viewable 우선→면적→낮은 id) 순위로 선택한다. 제목+`WM_CLASS` 일치 후보 중 viewable 메인 창을 결정적으로 고른다.
- 실측(Xvfb 1280×720 + xfwm4, `_NET_WM_PID` 없는 800×600 최소화 창 `0x400001` + 400×300 viewable 창 `0x400002`, 제목 `PUBG Duplicate`, 동일 `WM_CLASS`): pre-fix ignored `real_x11_pidless_minimized_duplicate_selects_viewable` **0 passed / 1 failed**(0.12 s) — `selected=None`. post-fix **1 passed / 0 failed**(3.99 s) — `selected=0x400002`, `segments=3`, MP4 `78,850 B`, RGB `31,31,190`(파랑).
- 회귀: `real_xwayland_duplicate_title_window`(XWayland 24.1.6 + sway headless, 중복 제목·다른 `WM_CLASS`, PID 프로퍼티 없음) **1 passed / 0 failed**(7.73 s) — `ready_ms=649`, `window=0x800020`, `bytes=201,809`, `segments=6`, `frames=24`, `mean_luma=245.44`.
- 게이트: `cargo test` **138 passed / 0 failed / 43 ignored**(7.26 s), `cargo build --offline --features custom-protocol` 성공(29.06 s), Node 22 `npm test` **58 passed / 0 failed**. probe/final pressure io avg10 최대 `18.53`·활성 대형 빌드 0, 이 레인 잔류 프로세스 0(타 레인 Xvfb `:101`은 유지).
- 한계: Xvfb+xfwm4에서 만든 `_NET_WM_PID` 없는 동일 제목·동일 `WM_CLASS` 2창 경계만 실측했다. 실제 XWayland 최소화 중복 창, Xorg 실서버, 실제 PUBG/Proton/BattlEye 오버레이·런처 조합, 다중 모니터/DPI는 미검증이다.

### 3.28 XWayland 교차 PID 동일 제목·클래스 창의 sway window id 우선 선택

증거: `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-sway-window-id/{gate.sh,run_probe.sh,start_sway.sh,helper/main.c,pre-fix/run2/{test-1.log,test-2.log,capture-1.mp4,ids-1,ids-2,sway.log,sway.conf},post-fix/run1/{test-1.log,test-2.log,capture-1.mp4,ids-1,ids-2,sway.log,sway.conf},post-fix/reg3/{test-1.log,test-2.log,capture-1.mp4,sway.log,sway.conf},gate-cargo-test.log,gate-cargo-build.log,gate-npm-test.log,cargo-test.log,cargo-build.log,npm-test.log}`

- 발견: `_NET_WM_PID` 없는 서로 다른 PID의 XWayland 두 창이 같은 제목(`PUBG Duplicate`)과 `WM_CLASS`(`fullmoon-target/fullmoon-target`)를 공유하면 `window_for`가 PID로 찾지 못하고, `window_by_match`는 PID를 구분하지 못해 더 큰 720×405 decoy 창을 선택한다.
- 수정: `wayland_capture::sway_x11_window_for_pid`가 sway IPC 트리에서 해당 PID가 소유한 고유 X11 `window` ID를 반환하고, `xreplay::resolve_window`/`select_backend`와 `pubg_events::select_linux_target`이 X11 상태가 유효한 exact ID를 먼저 사용한다. 같은 PID에 PID-less 창이 여럿이면 exact 선택을 포기하고 기존 viewable 우선→면적→낮은 id `window_by_match` 폴백을 유지한다.
- 실측(Debian `xwayland` 24.1.6 + sway 1.10.1 headless `1280×720`, `_NET_WM_PID` 없는 720×405 빨강 decoy PID와 480×270 파랑 target PID가 제목·`WM_CLASS` 공유): pre-fix 녹화 ignored `real_xwayland_cross_pid_duplicate_selects_sway_window` **0 passed / 1 failed**(4.57 s) — `target=0x600001:480x270 decoy=0x400001:720x405 selected=0x400001`, RGB `189,31,30`(빨강 decoy); 이벤트 ignored `real_xwayland_cross_pid_duplicate_event_targets_sway_window` **0 passed / 1 failed**(0.14 s) — `target=0x400001 decoy=0x600001 selected=0x600001`. post-fix 녹화 **1 passed / 0 failed**(4.40 s) — `selected=0x600001`, `ready_ms=27`, `segments=3`, MP4 `11,790 B`/`3.003 s`/H.264 `1280×720` `90 frames`, RGB `31,31,190`(파랑 target); 이벤트 **1 passed / 0 failed**(0.13 s) — `selected=0x600001`, `ready_ms=24`. 이미지 열람 없이 수치만 사용했다.
- 회귀: 3.13 XWayland 중복 제목·다른 `WM_CLASS` 녹화/이벤트 **각 1 passed / 0 failed**(8.97 s/0.57 s) — `ready_ms=551/560`, `bytes=208,754`, `segments=6`, `frames=24`, `mean_luma=245.73`.
- 게이트: `cargo test` **138 passed / 0 failed / 45 ignored**(5.23 s), `cargo build --offline --features custom-protocol` 성공(20.02 s), Node 22 `npm test` **58 passed / 0 failed**(1035 ms). 전 단계 pressure io avg10 최대 `18.96`·활성 대형 빌드 0, 이 레인 잔류 sway/Xwayland/helper/xmessage/ffmpeg 0.
- 한계(정직): sway IPC가 PID별 X11 `window` ID를 제공하는 단일 XWayland 창 경계만 실측했다. 같은 PID의 PID-less 다중 창, sway 외 compositor, Xorg 실서버, 실제 PUBG/Proton/BattlEye 다중 창·다중 모니터/DPI는 미검증이다.

### 3.29 XWayland 같은 PID PID-less 다중 창 + 타 PID decoy에서 sway window id 순위 선택

증거: `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-sway-window-set/{gate.sh,run_probe.sh,start_sway.sh,helper/main.c,pre/{r1/{test-1.log,test-2.log,capture-1.mp4,ids-1,ids-2,sway.log,sway.conf}},post/r1/{test-1.log,test-2.log,capture-1.mp4,ids-1,ids-2,sway.log,sway.conf},post/reg3/{test-1.log,test-2.log,capture-1.mp4,sway.log,sway.conf},gate-cargo-test.log,gate-cargo-build.log,gate-npm-test.log,cargo-test.log,cargo-build.log,npm-test.log}`

- 발견: sway IPC로 PID의 X11 `window` ID를 하나만 기대던 경로가 같은 PID의 PID-less 창이 2개(480×270 메인 + 240×135 오버레이)면 exact 선택을 포기하고 `window_by_match`로 폴백해, 같은 제목·`WM_CLASS`를 공유하는 다른 PID의 720×405 decoy를 선택한다.
- 수정: `wayland_capture::sway_x11_windows_for_pid`가 PID 소유 고유 X11 `window` ID 집합을 수집하고, `xreplay::sway_x11_window_for_pid`가 X11 상태를 읽어 `preferred_window`(viewable 우선→면적→낮은 id) 순위로 선택한다. `xreplay::resolve_window`/`select_backend`와 `pubg_events::select_linux_target`이 이 경로를 우선 사용하고 exact 후보가 없을 때만 기존 title/`WM_CLASS` 폴백을 유지한다.
- 실측(Debian `xwayland` 24.1.6 + sway 1.10.1 headless `1280×720`, `_NET_WM_PID` 없는 target PID 창 2개 480×270 파랑·240×135 초록 + decoy PID 창 720×405 빨강, 제목 `PUBG Duplicate`·`WM_CLASS fullmoon-target/fullmoon-target` 공유): pre-fix 녹화 ignored `real_xwayland_multi_window_cross_pid_decoy_selects_own_main` **0 passed / 1 failed**(4.65 s) — `selected=0x600001`(decoy), RGB `189,31,30`; 이벤트 ignored `real_xwayland_multi_window_cross_pid_decoy_event_targets_own_main` **0 passed / 1 failed**(0.45 s) — `selected=0x600001`. post-fix 녹화 **1 passed / 0 failed**(8.36 s) — `selected=0x400001`, `ready_ms=27`, `segments=3`, MP4 `11,794 B`/`3.000000 s`/H.264 `1280×720` `90 frames`, RGB `31,31,190`(파랑 target); 이벤트 **1 passed / 0 failed**(0.52 s) — `selected=0x600001`, `ready_ms=27`(같은 PID의 viewable 창 중 최대 면적 메인). 이미지 열람 없이 수치만 사용했다.
- 회귀: 3.28 교차 PID 단일 창 녹화/이벤트 **각 1 passed / 0 failed**(5.15 s/0.15 s) — `selected=0x600001`, `ready_ms=27/28`, MP4 `12,310 B`, RGB `31,31,190`.
- 게이트: `cargo test` **138 passed / 0 failed / 47 ignored**(5.69 s), `cargo build --offline --features custom-protocol` 성공(17.76 s), Node 22 `npm test` **58 passed / 0 failed**(1290.8 ms). 전 단계 pressure io avg10 최대 `19.15`·활성 대형 빌드 0, 이 레인 잔류 sway/Xwayland/helper/xmessage/ffmpeg 0.
- 한계(정직): sway IPC가 PID별 X11 `window` ID를 제공하는 단일 XWayland 세션에서 같은 PID 2창 + 타 PID decoy 경계만 실측했다. 실제 PUBG/Proton/BattlEye 다중 창, sway 외 compositor, Xorg 실서버, 다중 모니터/DPI는 미검증이다.

### 3.30 Wayland 다중 출력(다른 해상도·오프셋·스케일)에서 PUBG ROI 좌표 정합성

증거: `/mnt/ssd120/evidence/fullmoon-pubg/multi-monitor-roi/{gate.sh,start_sway_roi.sh,run_probe.sh,probe_tree.sh,helper/{roi_window.c,roi-window},run3/outputs.json,pre-fix/r2/test-1.log,post-fix/r4/test-1.log,reg-move/{run_measure.sh,run_event_and_gates.sh,run-1798412210/{record-test.log,ffprobe.json,wayland-move.mp4},event-1798413668/event-test.log},cargo-test.log,cargo-build.log,npm-test.log}`

- 발견: 네이티브 Wayland 이벤트 감지는 출력 전체를 640×360으로 받아 `Vision`에 넣는데, `Vision`은 프레임이 게임 창 자체라고 가정해 320×180 캐논 `FEED_ROI`/`CENTER_ROI`를 그대로 읽었다. 게임 창이 다른 해상도·오프셋·스케일의 출력 일부만 차지하면 킬피드·센터 배너 ROI가 창 밖을 가리켜 이벤트를 놓친다(X11 `x11grab -window_id`는 창 단위 캡처라 영향 없음).
- 수정: `wayland_capture::view_fraction_in_output`이 sway `get_tree` 뷰 `rect`와 `get_outputs` 출력 `rect`(둘 다 논리 좌표라 scale 독립)로 출력 내 창 비율을 계산하고, `pubg_events::canonical_content_rect`/`map_roi`가 이를 320×180 캐논 사각형으로 옮겨 두 ROI를 창 콘텐츠 안에 매핑한다. `run_wayland_target`은 시작 시(`spawn_blocking`)와 1초마다 `sway_content_fraction_for_pid`(`swaymsg get_tree`+`get_outputs`, 호출당 2초 상한)로 창 사각형을 갱신하고 일시적 IPC 실패 시 마지막 값을 유지하며, 사각형이 바뀌면 `Vision` 베이스를 재시드한다. X11 경로는 `analyse_stream(..., None)`으로 기존 ROIs를 유지한다.
- 실측(sway 1.10.1 headless 2출력: `HEADLESS-1` 1600×900@(0,0) scale 1, `HEADLESS-2` 1280×720@(1600,0) scale 2 → 논리 640×360. 네이티브 Wayland helper 창 480×270을 전역 (1760,90)에 배치 → fraction `(0.25,0.25,0.75,0.75)`·canonical content `{x:80,y:45,w:240,h:135}`. helper는 GO 파일 생성 후 창 자체의 320×180 캐논 우상단에 킬피드 행(ALPHA/BETA+금색 headshot+GAMMA/DELTA)을 그린다): pre-fix(매핑 없이 출력 전체 ROI) ignored `real_wayland_offset_scaled_window_roi_detects_kill` **0 passed / 1 failed**(10.52 s) — `no kill-feed event detected inside the offset/scaled output window`; post-fix **1 passed / 0 failed**(3.14 s) — `wayland_offset_scaled_roi_event output=HEADLESS-2 target=1280x720 select_ms=49 detected=Some("headshot") elapsed_ms=2297`. 이미지 열람 없이 수치만 사용했다.
- 회귀: 3.19 Wayland 출력 이동 녹화 **1 passed / 0 failed**(6.96 s) — `segments 3→6`, RGB `189,31,30→31,31,190`, MP4 `707,940 B`/`5.033333 s`/H.264 `1280×720` `151 frames`; 이벤트 `real_wayland_output_move_keeps_event_detection` **1 passed / 0 failed**(4.70 s) — `initial_output=HEADLESS-1 next_output=HEADLESS-2 restarts=1 alive_after=true`.
- 게이트: `cargo test` **143 passed / 0 failed / 48 ignored**(5.69 s), `cargo build --offline --features custom-protocol` 성공(25.87 s), Node 22 `npm test` **58 passed / 0 failed**(1190.1 ms). 전 단계 게이트 pressure io avg10 < 20(로그상 통과값 최대 17.51, 세션 관측 최대 18.93)·활성 대형 빌드 0, 이 레인 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/multi-monitor-roi/`(약 1.8 MB).
- 한계(정직): sway headless 2출력(서로 다른 해상도·오프셋·scale 2)에서 네이티브 Wayland 창 1개와 합성 킬피드 helper로만 실측했다. 실제 PUBG/Proton/BattlEye Wayland 게임, XWayland/Xorg 다중 모니터, 물리 모니터 hotplug·회전·1.5 외 fractional scale, 게임 중 창 이동/전체화면 전환과 ROI 재시드, GNOME/KDE 포털 Wayland는 미검증이다(출력 transform 90/180/270과 fractional scale 1.5는 3.31에서 후속 검증). X11 `x11grab -window_id` 경로는 코드상 `content=None`으로 기존 ROI를 유지하지만 별도 다중 모니터 E2E 실측은 하지 않았다.

### 3.31 Wayland 출력 회전(90/180/270) 및 fractional scale 1.5에서 PUBG ROI 좌표·HUD 방향 정합성

증거: `/mnt/ssd120/evidence/fullmoon-pubg/fractional-scale-rot/{gate.sh,start_sway.sh,run_probe.sh,helper/{roi_window.c,roi-window},bounds/{rot90,rot180,rot270,fs15}.log,pre-fix/rot90/test-1.log,final/{rot90,rot180,rot270,rot0,fs15}/{test-1.log,sway.conf,outputs.json,gate.log},cargo-test.log,cargo-build.log,npm-test.log,npm-build.log}`

- 발견: `wlr-screencopy`는 회전된 출력을 모드 크기의 비회전 버퍼로 돌려준다(90/270은 축 교환, 180은 양축 반전). 3.30은 논리 fraction을 그대로 써서 회전 출력에서 창 사각형과 HUD 방향이 모두 틀렸고(rot90 pre-fix content `Rect {x:71,y:13,w:213,h:38}`, 실제 버퍼 bbox `(920,160..1189,639)`→canonical `{x:230,y:40,w:68,h:120}`), bbox만 옮겨도 회전된 글자에서 방향 의존 feature(rows/span/edge)가 무너져 rot180 중간 실측은 `fg=0.0134`·`edge=0.0196`으로 문턱 아래였다.
- 수정: `wayland_capture`가 sway `get_outputs`의 `transform`을 읽어 `buffer_fraction`/`transform_rotation`으로 버퍼 방향 fraction과 회전각을 계산하고(지원하지 않는 mirrored/flipped transform은 `None`→기존 폴백), `sway_content_fraction_for_pid`가 `(fraction, rotation)`을 반환한다. `pubg_events`의 `ContentMap { x, y, w, h, rotation }`이 캐논 HUD 좌표를 버퍼 방향으로 사상하고, `Vision::feature`는 640×360 프레임에서 창의 upright 320×180 축으로 직접 샘플링해 `span_x`/`bands`/`edge`를 회전과 무관하게 유지한다. 시작 시와 1초 폴링 모두 회전을 전달하고 X11 경로는 기존 `content=None` ROIs를 유지한다.
- 실측(sway 1.10.1 headless 2출력: `HEADLESS-1` 1600×900@(0,0), `HEADLESS-2` 1280×720@(1600,0)·네이티브 Wayland helper 480×270@logical (160,90); `bounds/*.log`는 wlr-screencopy 버퍼 bbox 수치): rot90 bbox `(920,160..1189,639)`→content `{x:230,y:40,w:68,h:120,rotation:90}`·target `1280×720`·`select_ms=49`·`detected=Some("headshot")`·`elapsed_ms=2097`; rot180 bbox `(640,360..1119,629)`→`{x:160,y:90,w:120,h:68,rotation:180}`·`select_ms=51`·`elapsed_ms=2301`; rot270 bbox `(90,80..359,559)`→`{x:23,y:20,w:67,h:120,rotation:270}`·`select_ms=48`·`elapsed_ms=2297`. pre-fix rot90 ignored `real_wayland_offset_scaled_window_roi_detects_kill` **0 passed / 1 failed**(10.53 s) → post-fix rot90/180/270 **각 1 passed / 0 failed**(2.94/3.12/3.15 s). 이미지 열람 없이 수치만 사용했다.
- 회귀·확장: rot0(1280×720, 창 480×270@(160,90)) content `{x:40,y:23,w:120,h:67,rotation:0}`·`select_ms=50`·`detected=Some("headshot")`·`elapsed_ms=2499` **1 passed / 0 failed**; fractional scale 1.5(`HEADLESS-2` mode 1920×1080 scale 1.5→logical 1280×720, bbox `(240,135..959,539)` in 1920×1080) target `1920×1080`·content `{x:40,y:23,w:120,h:67,rotation:0}`·`select_ms=64`·`elapsed_ms=2312` **1 passed / 0 failed**(pre-fix 0/1).
- 게이트: `cargo test` **145 passed / 0 failed / 48 ignored**(5.66 s; 신규 2 tests: `buffer_fraction_follows_sway_output_transform`, `vision_maps_feed_roi_into_rotated_window_content`), `cargo build --offline --features custom-protocol` 성공(23.59 s), Node 22 `npm test` **58 passed / 0 failed**(826.8 ms), `npm run build` 성공(2.38 s). 전 단계 pressure io avg10 < 20(세션 관측 최대 18.65)·활성 대형 빌드 0, 이 레인 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/fractional-scale-rot/`(약 264K).
- 한계(정직): sway headless 2출력에서 합성 킬피드 helper 창 1개로만 실측했다. 실제 PUBG/Proton/BattlEye Wayland, 물리 모니터 회전·hotplug, 1.25 등 1.5 외 fractional scale, mirrored/flipped transform(코드상 `None` 폴백), XWayland/Xorg 다중 모니터, GNOME/KDE 포털, 게임 중 창 이동·전체화면 전환과 ROI 재시드는 미검증이다.

### 3.32 Wayland flipped transform(flipped/flipped-90/flipped-180/flipped-270)에서 PUBG ROI 좌표·HUD 방향 정합성

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-flipped-transforms/{gate.sh,start_sway.sh,run_probe.sh,helper/{roi_window.c,roi-window},pre/{f0,f90,f180,f270}/{test-1.log,outputs.json,sway.conf,sway.log},post/{f0,f90,f180,f270}/{test-1.log,outputs.json,sway.conf,sway.log},reg/f90/{test-1.log,outputs.json,sway.conf,sway.log},cargo-test.log,cargo-build.log,npm-test.log,npm-build.log}`

- 발견: `sway get_outputs`가 `flipped`, `flipped-90`, `flipped-180`, `flipped-270`를 보고하지만 3.31 코드는 `buffer_fraction`/`transform_rotation`에서 이 4종을 `None`으로 폴백해 `sway_content_fraction_for_pid`가 창 위치를 반환하지 못했다(실제 로그 `fraction=None content=None`). pre-fix ignored E2E 4종은 모두 **0 passed / 1 failed**(10.30~10.42 s)였다.
- 수정: `wayland_capture::buffer_fraction`이 flipped 4종의 버퍼 방향 fraction(`(1-x-w,y)`/`(1-y-h,1-x-w)`/`(x,1-y-h)`/`(y,x)`와 축 교환)을 계산하고 `transform_orientation`이 `(rotation, flipped)`를 반환한다. `pubg_events::ContentMap`에 `flipped`를 추가해 HUD 캐논 좌표를 flipped 회전·반전 축으로 샘플링하며 시작·1초 폴링과 X11 `content=None` 경로를 유지한다.
- 실측(sway 1.10.1 headless 2출력, `HEADLESS-2` 1280×720·helper 480×270@logical (160,90), wlr-screencopy bbox 수치): flipped bbox `(640,90..1119,359)`→content `{x:160,y:23,w:120,h:67,rotation:0,flipped:true}`·`select_ms=48`·`elapsed_ms=2496`; flipped-90 `(920,80..1189,559)`→`{x:230,y:20,w:68,h:120,rotation:90,flipped:true}`·`select_ms=47`·`elapsed_ms=2293`; flipped-180 `(160,360..639,629)`→`{x:40,y:90,w:120,h:68,rotation:180,flipped:true}`·`select_ms=47`·`elapsed_ms=2294`; flipped-270 `(90,160..359,639)`→`{x:23,y:40,w:67,h:120,rotation:270,flipped:true}`·`select_ms=49`·`elapsed_ms=2298`. post-fix ignored E2E 4종 **각 1 passed / 0 failed**(3.09~3.17 s, 모두 `detected=Some("headshot")`). 이미지 열람 없이 수치만 사용했다.
- 회귀: unflipped rot90 content `{x:230,y:40,w:68,h:120,rotation:90,flipped:false}`·`select_ms=50`·`elapsed_ms=2300` **1 passed / 0 failed**(3.15 s).
- 게이트: `cargo test` **146 passed / 0 failed / 48 ignored**(5.23 s; 신규 1 test `vision_maps_feed_roi_into_flipped_window_content`, 기존 `buffer_fraction_follows_sway_output_transform`에 flipped 4종 bbox 검증 추가), `cargo build --offline --features custom-protocol` 성공(21.40 s), Node 22 `npm test` **58 passed / 0 failed**(1029.4 ms), `npm run build` 성공(1.98 s). 전 단계 pressure io avg10 < 20(세션 최대 19.54)·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-flipped-transforms/`(약 352K).
- 한계(정직): sway headless 2출력에서 합성 킬피드 helper 창 1개로만 실측했다. 실제 PUBG/Proton/BattlEye Wayland, 물리 모니터 회전·hotplug, 1.25 등 1.5 외 fractional scale, XWayland/Xorg 다중 모니터, GNOME/KDE 포털, 게임 중 창 이동·전체화면 전환과 ROI 재시드는 미검증이다.

### 3.33 Wayland 창이 출력 경계 밖으로 일부 벗어난 경우 PUBG HUD ROI 정합성

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-offscreen/{gate.sh,start_sway.sh,run_probe.sh,helper/{roi_window.c,roi-window},pre/{test-1.log,outputs.json,sway.conf,sway.log},post/{test-1.log,outputs.json,sway.conf,sway.log},reg-{rot90,flip0,fs125}/{test-1.log,outputs.json,sway.conf,sway.log},cargo-test.log,cargo-build.log,npm-test.log,npm-build.log}`

- 발견: `canonical_content_rect`가 창 fraction을 0..320/180으로 먼저 clamp해 창이 출력 밖으로 일부 나가면 `ContentMap`의 위치·폭이 잘렸다. 1280×720 `HEADLESS-2`에 480×270 helper를 logical (-240,90)에 배치하면 fraction `(-0.1875,0.125,0.375,0.375)`인데 pre-fix content는 `{x:0,y:23,w:60,h:67}`로 축소돼 FEED_ROI가 금색 headshot 표식을 놓쳤다. pre-fix ignored E2E `real_wayland_offset_scaled_window_roi_detects_kill` **0 passed / 1 failed**(3.09 s) — `left: Some("kill")`, `right: Some("headshot")`.
- 수정: `ContentMap` 좌표를 부호 있는 미클리핑 `i32`로 유지하고 `canonical_content_rect`는 출력과 겹치는 경우에만 창 전체 기하를 반환한다. `map_roi`는 매핑 bbox를 320×180 캐논 프레임으로 교집합해 부분 가시 ROI를 허용하고, `Vision::feature`의 샘플별 프레임 경계 검사가 화면 밖 픽셀을 건너뛴다. 단위 테스트 `vision_maps_roi_for_partially_offscreen_window`와 `canonical_content_rect_tracks_output_offset_and_scale`의 미클리핑 검증을 추가했다.
- 실측(sway 1.10.1 headless 2출력, helper 480×270@logical (-240,90)): post-fix content `{x:-60,y:23,w:120,h:67,rotation:0,flipped:false}`, ignored E2E **1 passed / 0 failed**(2.87 s) — `select_ms=47`, `detected=Some("headshot")`, `elapsed_ms=2092`. 회귀는 rot90 `select_ms=52`·`elapsed_ms=2304`, flip0 `select_ms=53`·`elapsed_ms=2305`, fractional scale 1.25(target `1600×900`) `select_ms=54`·`elapsed_ms=2301`로 3종 모두 **1 passed / 0 failed**·`detected=Some("headshot")`였다. 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **147 passed / 0 failed / 48 ignored**(5.32 s; 신규 1 test `vision_maps_roi_for_partially_offscreen_window`, 기존 canonical 테스트에 미클리핑 좌표·경계 밖 ROI 검증 추가), `cargo build --offline --features custom-protocol` 성공(18.39 s), Node 22 `npm test` **58 passed / 0 failed**(835.5 ms), `npm run build` 성공(1.71 s). 전 단계 pressure io avg10 < 20(기록된 게이트 최대 6.81)·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-offscreen/`(약 188K).
- 한계(정직): 정적으로 왼쪽으로 partially offscreen인 helper 창 1개만 실측했다. 상·하·우 경계 클리핑, 게임 중 창 이동·전체화면 전환 순간의 ROI 재시드, 물리 모니터 회전·hotplug, 1.25 외 fractional scale(1.5는 3.31), XWayland/Xorg 다중 모니터, GNOME/KDE 포털, 실제 PUBG/Proton/BattlEye Wayland는 미검증이다.

### 3.34 Wayland 창 하단 경계 partially offscreen에서 단일 HUD ROI만 가시할 때 PUBG 이벤트 감지

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-center-offscreen/{gate.sh,start_sway.sh,run_probe.sh,helper/{roi_window.c,roi-window},pre/{test-1.log,run.out,outputs.json,sway.conf,sway.log},post/{test-1.log,outputs.json,sway.conf,sway.log},reg-{offscreen,rot90,fs125}/{test-1.log,outputs.json,sway.conf,sway.log},cargo-test.log,cargo-build.log,npm-test.log,npm-build.log}`

- 발견: `Vision::analyze`가 `ContentMap`이 있을 때 `FEED_ROI`와 `CENTER_ROI`가 둘 다 매핑되지 않으면 `Vec::new()`로 조기 반환했다. 1280×720 `HEADLESS-2`에 480×270 helper를 logical (160,640)에 배치하면 fraction `(0.125,0.8889,0.375,0.375)`·content `{x:40,y:160,w:120,h:68}`이고, `FEED_ROI`는 `{120,161,39,19}`로 화면 안에 남지만 `CENTER_ROI`는 화면 아래로 완전히 벗어나 `None`이다. pre-fix ignored E2E `real_wayland_offset_scaled_window_roi_detects_kill` **0 passed / 1 failed**(10.53 s) — `left: None`, `right: Some("headshot")`.
- 수정: `Vision::feature`가 content 매핑에서 해당 ROI가 프레임과 전혀 겹치지 않으면 `Features::default()`를 반환한다. `Vision::analyze`의 두 ROI 동시 매핑 요구 조기 반환을 제거해 화면에 남은 ROI를 독립적으로 분석한다. 단위 테스트 `vision_analyzes_each_visible_roi_when_other_roi_is_offscreen`가 하단 crop(FEED만 가시→Headshot+Kill)과 상단 crop(CENTER만 가시→Kill 배너)을 모두 검증한다.
- 실측(sway 1.10.1 headless 2출력, helper 480×270@logical (160,640)): post-fix content `{x:40,y:160,w:120,h:68,rotation:0,flipped:false}`, ignored E2E **1 passed / 0 failed**(3.09 s) — `select_ms=47`, `detected=Some("headshot")`, `elapsed_ms=2293`. 회귀는 왼쪽 partially offscreen content `{-60,23,120,67}`(`select_ms=46`·`elapsed_ms=2293`), rot90 `{230,40,68,120,90}`(`47`·`2294`), fractional scale 1.25(target `1600×900`, `50`·`2296`) 모두 **1 passed / 0 failed**·`detected=Some("headshot")`였다. 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **148 passed / 0 failed / 48 ignored**(5.27 s; 신규 1 test), `cargo build --offline --features custom-protocol` 성공(16.01 s), Node 22 `npm test` **58 passed / 0 failed**(838.7 ms), `npm run build` 성공(1.39 s). 전 단계 pressure io avg10 < 20(기록된 게이트 최대 5.26)·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-center-offscreen/`(약 292K).
- 한계(정직): sway headless 2출력에서 합성 helper 창의 하단 경계 crop E2E 1건과 상단 crop 단위 테스트만 실측했다. 우측 경계·다중 경계 동시 crop, 게임 중 창 이동·전체화면 전환 순간의 ROI 재시드, 물리 모니터 회전·hotplug, XWayland/Xorg 다중 모니터, GNOME/KDE 포털, 실제 PUBG/Proton/BattlEye Wayland는 미검증이다.

### 3.35 Wayland 창 우측 경계 partially offscreen에서 부분 가시 CENTER_ROI 배너 감지

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-right-edge/{gate.sh,start_sway.sh,run_probe.sh,helper/{roi_window.c,roi-window},pre-run.out,post-run.out,reg-offscreen-run.out,reg-center-offscreen-run.out,reg-rot90-run.out,reg-fs125-run.out,right50-run.out,cargo-test.log,cargo-build.log,npm-test.log,npm-build.log}` (실행 디렉터리 `/mnt/ssd120/evidence/fullmoon-pubg/wf-banner-{pre,post,50}`, `wf-reg-{offscreen,center-offscreen,rot90,fs125}`)

- 발견: `Vision::feature`가 ROI 특징량을 `roi.w × roi.h` 전체 면적으로 나누고 `span_x`도 전체 ROI 폭으로 계산해, 창이 출력 오른쪽 경계 밖으로 나가 `FEED_ROI`는 완전히 화면 밖이고 `CENTER_ROI`만 부분 가시할 때 가시 픽셀이 화면 밖 면적만큼 희석됐다. 1280×720 `HEADLESS-2`에 480×270 helper를 logical (1120,90)에 배치하면 fraction `(0.875,0.125,0.375,0.375)`·content `{x:280,y:23,w:120,h:67}`(창 왼쪽 160 px=33%만 가시)이고 `FEED_ROI`는 `None`, `CENTER_ROI`는 `{309,45,11,20}`이다. pre-fix 단위 테스트 `vision_detects_banner_in_partially_visible_right_edge_roi` **0 passed / 1 failed**(0.18 s, `[]`), ignored E2E `real_wayland_offset_scaled_window_roi_detects_kill` **0 passed / 1 failed**(10.44 s) — `left: None`, `right: Some("kill")`. (증거용 C helper의 5×7 폰트가 일부 글자만 렌더하던 것도 이번 회차에 A–Z 전체로 보완한 뒤 측정했다.)
- 수정: `Vision::feature`가 실제로 프레임 안에서 샘플한 픽셀 수(`sampled`)로 fg/edge/red/changed를 정규화하고, `span_x`와 `bands`의 `row_min`을 가시 열 폭(`visible_w`) 기준으로 계산한다. 샘플이 0이면 `Features::default()`를 반환한다. `ContentMap`이 없거나 ROI가 완전히 보이면 `sampled=roi.w×roi.h`·`visible_w=roi.w`라 기존 수치와 동일하다. 단위 테스트 `vision_detects_banner_in_partially_visible_right_edge_roi`(1280×720 프레임에 helper 레이아웃 그대로 렌더) 추가.
- 실측(sway 1.10.1 headless 2출력, helper 480×270): post-fix content `{x:280,y:23,w:120,h:67,rotation:0,flipped:false}`, ignored E2E **1 passed / 0 failed**(3.08 s) — `select_ms=47`, `detected=Some("kill")`, `elapsed_ms=2294`. 같은 우측 경계의 50% 가시 창(logical (1040,90), content `{260,23,120,67}`) 배너도 **1 passed / 0 failed**·`detected=Some("kill")`(`select_ms=54`, `elapsed_ms=2286`). 회귀는 왼쪽 partially offscreen(`select_ms=52`·`elapsed_ms=2300`), 하단 경계 center-offscreen(`49`·`2302`), rot90(`49`·`2296`), fractional scale 1.25(target `1600×900`, `51`·`2303`) 모두 **1 passed / 0 failed**·`detected=Some("headshot")`였다. 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **149 passed / 0 failed / 48 ignored**(5.76 s; 신규 1 test), `cargo build --offline --features custom-protocol` 성공(21.89 s), Node 22 `npm test` **58 passed / 0 failed**(831.4 ms), `npm run build` 성공(2.18 s). 전 단계 pressure io avg10 < 20(기록된 게이트 최대 14.20)·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-right-edge/`(약 252K).
- 한계(정직): sway headless 2출력에서 합성 helper 창의 우측 경계 두 지점(창 33%·50% 가시, FEED offscreen·CENTER 부분 가시)과 1280×720 단위 프레임만 실측했다. 창이 90% 이상 화면 밖이어 HUD가 사실상 안 보이는 경우, 우측과 상·하 경계 동시 crop, 게임 중 창 이동·전체화면 전환 순간의 ROI 재시드, 물리 모니터 회전·hotplug, XWayland/Xorg 다중 모니터, GNOME/KDE 포털, 실제 PUBG/Proton/BattlEye Wayland는 미검증이다.

### 3.36 Wayland 게임 중 창 이동·리사이즈·전체화면 전환 시 PUBG ROI 재시드

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-reseed/{gate.sh,start_sway.sh,run_probe.sh,probe_geometry.py,helper/{roi_window.c,roi-window},pre-run.out,gate-cargo-test.log,cargo-test.log,gate-cargo-build.log,cargo-build.log,gate-npm-test.log,npm-test.log,gate-npm-build.log,npm-build.log}` (실행 디렉터리 `/mnt/ssd120/evidence/fullmoon-pubg/wf-reseed-{pre,post-3,post-move,post-resize,reg-offset}`, 기하 프로브 `wf-reseed-probe2/geometry.log`)

- 발견: `analyse_stream`이 `content`가 바뀌면 `vision = Vision::with_content(current)`로 상태를 통째로 교체해, 창 이동·전체화면 전환 순간 화면에 남아 있던 같은 킬피드가 새 이벤트로 재감지됐다. pre-fix ignored E2E `real_wayland_mid_session_roi_reseed_keeps_event_detection` **0 passed / 1 failed**(7.47 s, `duplicates=["headshot","kill"]`). 1차 수정(재시드 1프레임만 `changed` 억제)도 실패해 계측으로 원인을 확인했다: 1초 content 폴링이 새 rect를 먼저 알려 캡처 프레임이 1프레임 뒤처지고(`frames=11` 구 레이아웃, `frames=12` 신 레이아웃에서 `changed=0.994`), 새 스케일에서 `feed_energy-baseline`이 0.110으로 커져 정지 중이던 피드가 `feed_active=false` 상태에서 새 행으로 오인됐다.
- 수정: `Vision`에 `reseat_warmup`(2프레임)을 두고 `reseat_content`는 content가 실제로 바뀔 때만 warm-up을 무장한다. warm-up 프레임은 감지를 보류하고 그 프레임 특징량으로 `baseline`(feed/center/global_luma)을 새 기하에 맞게 스냅샷하며 `previous` luma를 교체한다. warm-up 후 같은 피드는 `changed≈0`·`energy_diff<0.028`로 재방출되지 않고 새 행은 `changed` 스파이크로 검출되며 `feed_active`/`center_state`/`feed_last_emit` 이벤트 상태는 유지된다. 단위 테스트 `vision_reseat_keeps_in_flight_state_and_detects_new_events` 추가, `Vision::with_content` 전체 교체 제거.
- 실측(sway 1.10.1 headless 2출력, HEADLESS-2 1280×720, helper 480×270@(160,90), 초기 content `{x:40,y:23,w:120,h:67}`): fullscreen → `{x:0,y:0,w:320,h:180}`·`reseed_ms=41`·`first_detected=Some("headshot")`·`first_ms=2457`·`duplicates=[]`·`next_detected=Some("headshot")`·`restarts=0`·`elapsed_ms=8710` **1 passed / 0 failed**(9.55 s); move → `{x:160,y:45,w:120,h:68}`·`reseed_ms=41`·`first_ms=2251`·`duplicates=[]`·next headshot **1/0**(9.42 s); resize → `{x:20,y:11,w:160,h:90}`·`reseed_ms=44`·`first_ms=2258`·`duplicates=[]`·next headshot **1/0**(9.48 s). 회귀 `real_wayland_offset_scaled_window_roi_detects_kill`(fractional scale 1.5, target `1920×1080`) **1 passed / 0 failed**(3.15 s, `select_ms=54`, `detected=Some("headshot")`, `elapsed_ms=2299`). 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **150 passed / 0 failed / 49 ignored**(5.54 s; 신규 unit 1·ignored E2E 1), `cargo build --offline --features custom-protocol` 성공(30.06 s), Node 22 `npm test` **58 passed / 0 failed**(550.9 ms), `npm run build` 성공(1.59 s). 전 단계 pressure io avg10 < 20(기록된 게이트 최대 17.41)·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-reseed/`(약 232K).
- 한계(정직): sway headless 2출력의 합성 helper 창 1개로 fullscreen/move/resize 3종만 실측했다. 재시드 2프레임 warm-up 동안(~0.7초) 새 이벤트가 시작되면 놓칠 수 있고, 회전/flipped 출력에서의 재시드(3.37에서 flipped-90 이동 1종 보완, 전 transform 조합은 미검증), 창이 화면 밖과 겹친 상태의 재시드, 1초 content 폴링 지연 단축, 다중 모니터 동시 이동, 물리 모니터 회전·hotplug, XWayland/Xorg, GNOME/KDE 포털, 실제 PUBG/Proton/BattlEye Wayland는 미검증이다.

### 3.37 Wayland 회전/flipped 출력에서 게임 중 빠른 PUBG ROI 재시드

증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-transform-reseed/{gate.sh,gate-final.log,gate-cargo-test.log,cargo-test.log,gate-cargo-build.log,cargo-build.log,gate-npm-test.log,npm-test.log,gate-npm-build.log,npm-build.log,helper/{roi_window.c,roi-window}}` (실행 디렉터리 `run-pre1`, `run-fx1`, `run-fx2`, `run-rg-{nmove,nresize,rot90,flip90}`)

- 발견: `9da4bab`의 2프레임 warm-up 뒤에도 `run_wayland_target`이 ROI/content 매핑을 1초 폴링해, 캡처 프레임보다 오래된 ROI로 분석하는 순간이 남았다. flipped-90 출력에서 창을 850 ms 뒤 이동하면 구 ROI가 새 위치 HUD와 겹쳐 같은 이벤트가 재방출됐고, pre-fix ignored E2E `real_wayland_rotated_mid_session_roi_reseed_keeps_event_detection`은 **0 passed / 1 failed**(6.87 s, `duplicates=["headshot","kill"]`)였다.
- 수정: `run_wayland_target`의 출력 소속 확인(`capture.output_matches_pid`)은 1초 주기로 유지하되, ROI/content 매핑 조회(`sway_content_fraction_for_pid`)를 캡처 프레임 직후·파이프 쓰기 전으로 옮겨 매 프레임 갱신한다. sway IPC 일시 실패 시 마지막 매핑을 유지한다. 기존 mid-session E2E는 공통 `run_wayland_mid_session_roi_reseed`/`WaylandReseedCase`로 리팩터링하고, `flipped-90` 초기 orientation `(90,true)`·logical `(220,90)` 이동·`reseed_delay=850ms` 케이스를 추가했다.
- 실측(sway 1.10.1 headless 2출력, `HEADLESS-2` 1280×720, helper 480×270): post-fix 신규 회전/flipped E2E **1 passed / 0 failed**(8.27 s) — `before={x:230,y:20,w:68,h:120,rotation:90,flipped:true}`, `after={x:230,y:5,w:68,h:120,rotation:90,flipped:true}`, `reseed_delay_ms=850`, `reseed_ms=43`, `first_detected=Some("headshot")`, `first_ms=2054`, `duplicates=[]`, `next_detected=Some("headshot")`, `restarts=0`, `elapsed_ms=7467`; 같은 신규 테스트 재실행도 **1/0**. 회귀는 unrotated move/resize **1/0**(9.44/9.70 s, `duplicates=[]`·`restarts=0`)와 static rot90/flipped-90 **1/0**(3.08/3.10 s, `select_ms=46/48`, `detected=Some("headshot")`). 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **150 passed / 0 failed / 50 ignored**(5.93 s; 신규 ignored E2E 1), `cargo build --offline --features custom-protocol` 성공(19.57 s), Node 22 `npm test` **58 passed / 0 failed**(931.9 ms), `npm run build` 성공(Vite 1.72 s). 전 단계 pressure io avg10 < 20(기록된 최대 19.40)·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-transform-reseed/`.
- 한계(정직): sway headless 2출력의 합성 helper 창 1개로 flipped-90 이동 1건과 unrotated·static 회귀만 실측했다. 모든 transform(90/180/270·flipped·flipped-180·flipped-270)의 동적 재시드, 창 밖 경계와 동시 재시드, 3fps ROI 조회에 따른 캡처 지연/FPS 영향, 실제 PUBG/Proton/BattlEye Wayland, 물리 모니터 회전·hotplug, GNOME/KDE 포털은 미검증이다.

## 4. 최종 테스트/빌드 게이트

| 게이트 | 결과 | 증거 |
|---|---|---|
| `cargo test` (workdir `launcher/src-tauri`, `CARGO_TARGET_DIR=/mnt/ssd240/build/cargo-target/fullmoon-pubg`) | **150 passed / 0 failed / 50 ignored**, exit 0 (테스트 5.93 s) | `/mnt/ssd120/evidence/fullmoon-pubg/wayland-transform-reseed/cargo-test.log` |
| `cargo build --offline --features custom-protocol` | **성공**, dev profile 19.57 s | `/mnt/ssd120/evidence/fullmoon-pubg/wayland-transform-reseed/cargo-build.log` |
| `npm test && npm run build` (workdir `launcher`, Node v22.16.0, 순차) | **58 tests / 58 pass / 0 fail / 0 skipped + build 성공** (Vite 1.72 s, npm test 931.9 ms), exit 0 | `/mnt/ssd120/evidence/fullmoon-pubg/wayland-transform-reseed/npm-test.log`, `/mnt/ssd120/evidence/fullmoon-pubg/wayland-transform-reseed/npm-build.log` |
| headless Chromium UI E2E | **40 screens / 124 checks / 0 errors** | `/mnt/ssd120/evidence/fullmoon-pubg/final3-ui.log`, `ui/report.json` |

- 빌드 산출물: `dist/index.html` 1.25 kB(gzip 0.70), CSS 92.45 kB(15.77), JS 본번들 327.95 kB(106.36), 부가 청크 0.13/1.41/13.35 kB.
- 참고: `npm test`는 `--experimental-strip-types`를 사용하므로 Node ≥22가 필요하다. 이 환경의 기본 `/usr/bin/node`는 v20.19.2여서 실패하며, `/opt/node22/bin` (v22.16.0)을 PATH 앞에 두고 실행해 통과시켰다.
- `cargo test`의 50개 ignored는 기존의 실기/네트워크/키링 opt-in 테스트와 PUBG 벤치마크·E2E, 미리보기 프록시·Linux 오디오·Wayland 실클립 테스트다. 그중 PUBG 관련 `measure_accuracy_and_cpu`와 `real_pubg_multipart`는 위 3.1/3.3, `real_preview_proxy`는 위 3.6, `real_linux_audio_capture`는 위 3.7, `real_wayland_capture`/`real_wayland_event_frames`는 위 3.8, `real_wayland_delayed_window`는 3.9, `real_wayland_delayed_event_target`는 3.10, `real_xwayland_window_without_pid`/`real_xwayland_event_target_without_pid`는 3.12, `real_xwayland_duplicate_title_window`/`real_xwayland_duplicate_title_event_target`는 3.13, `real_wayland_output_resize_keeps_recording`/`real_wayland_output_resize_keeps_event_detection`은 3.14, `real_x11_window_resize_keeps_recording`/`real_x11_window_resize_keeps_event_detection`은 3.15, `real_x11_window_unmap_resume_keeps_recording`/`real_x11_window_unmap_keeps_event_detection`은 3.16, `real_wayland_output_disable_resume_keeps_recording`/`real_wayland_output_disable_keeps_event_detection`은 3.17, `real_x11_window_recreate_resume_keeps_recording`/`real_x11_window_recreate_keeps_event_detection`은 3.18, `real_wayland_output_move_keeps_recording`/`real_wayland_output_move_keeps_event_detection`은 3.19, `real_x11_multi_window_records_main`/`real_x11_multi_window_event_targets_main`은 3.20, `real_wayland_multi_window_records_main`/`real_wayland_multi_window_event_targets_main`은 3.21, `real_linux_audio_capture_follows_default_sink_change`는 `linux-audio-pipewire-sink/`, `real_wayland_audio_capture_follows_default_sink_change`는 3.22, `real_linux_audio_monitor_reacts_to_default_sink_change`는 3.23, `real_linux_audio_capture_resumes_after_default_sink_recreate`는 3.24, `real_linux_audio_monitor_recovers_after_pulse_server_restart`는 3.25, `real_x11_minimized_larger_window_records_viewable_main`은 3.26, `real_x11_pidless_minimized_duplicate_selects_viewable`은 3.27, `real_xwayland_cross_pid_duplicate_selects_sway_window`/`real_xwayland_cross_pid_duplicate_event_targets_sway_window`는 3.28, `real_xwayland_multi_window_cross_pid_decoy_selects_own_main`/`real_xwayland_multi_window_cross_pid_decoy_event_targets_own_main`은 3.29, `real_wayland_offset_scaled_window_roi_detects_kill`은 3.30/3.31/3.32/3.33/3.34/3.35 증거로, `real_wayland_mid_session_roi_reseed_keeps_event_detection`은 3.36, `real_wayland_rotated_mid_session_roi_reseed_keeps_event_detection`은 3.37 증거로 별도 실행 검증했다.
- 초기 56-test 로그(`final-npm-*`, `final-npm-gate.log`)는 select 회귀 테스트 추가 전 기록이고, 57-test 로그(`native-theme-npm-gate.log`/`native-theme-cargo-gate.log`)는 미리보기 프록시 회귀 테스트 추가 전 기록이다. 현재 기준은 `npm test` 58개·`cargo test` 150개(50 ignored)이며 `wayland-transform-reseed/cargo-test.log`/`npm-test.log`/`npm-build.log` 및 위 3.5~3.37이 최종이다. 3.37에서 Node 22 `npm test` 58/58(931.9 ms)과 Vite build(1.72 s)를 재확인했다.

## 5. 증거 파일 목록 (`/mnt/ssd120/evidence/fullmoon-pubg/`)

- `native-theme-cargo-gate.log` — `cargo test` 119 passed/10 ignored 및 `cargo build --features custom-protocol`
- `native-theme-npm-gate.log` — Node 22 `npm test` 57/57 및 Vite build
- `final3-gate.log`, `webview-select-gate.log` — select 닫힘 수정 회차의 이전 게이트 로그
- `final3-ui.log`, `ui.mjs`, `ui/report.json`, `ui/*.png` — 40화면·124체크 headless Chromium UI E2E
- `tauri-app/run1/probe-editor.png`, `probe-editor-crop.png` — WebKitGTK 수정 전 select 가독성 결함
- `tauri-app/run2/probe_webkit_select.sh`, `probe-editor-{dark,light}.png`, `webview-dark-editor.png`, `webview-light-editor.png`, `webview-{dark,light}.log` — Tauri WebKitGTK 다크/라이트 실창 캡처
- `webview-select-contrast.json` — 닫힌 select 배경 대표 픽셀·WCAG 대비 측정
- `tauri-app/run3/open-{dark,light}.png`, `tauri-app/run3/webview-select-popup-before.json`, `tauri-app/run3/probe_select_popup2.sh` — 열린 select 팝업 수정 전 Tauri 실창 캡처·분석
- `tauri-app/popup-after-19m54A/{open,closed,scroll}-{dark,light}.png`, `probe_select_popup2.sh`, `webview-select-popup-after.json` — 수정 후 Tauri 실창 캡처·분석
- `webview-select-popup-contrast.json` — 열린 팝업 배경/텍스트/선택 행 및 WCAG 대비 전후 요약
- `pubg-measure.log` — 이벤트 감지 정확도/분석 CPU(2 해상도)
- `pubg-screen-reader-cpu.json`, `measure_screen_reader.py` — X11grab 화면 리더 CPU 실측 JSON과 스크립트
- `pubg-e2e-result.json`, `pubg-e2e-cargo.log`, `pubg-e2e-server.mjs`, `pubg-e2e-server.log`, `upload-e2e/request.json` — 실제 SNS v2 검증기를 붙인 PUBG 멀티파트 E2E
- `preview-proxy/{before-analysis.json,real-proxy.log,cargo-test.log,cargo-build.log,npm-gate.log,analyze.py}` — 미리보기 프록시 수정 전 픽셀 통계, CLI 실클립 프록시 실측, 최종 게이트
- `linux-audio/{run2/{test.log,analysis.json},run3/{test.log,analysis.json,audio-capture.mp4},run_capture.sh,analyze_capture.py,cargo-test.log,cargo-build.log}` — Linux CPU 오디오 수정 전 무음 진단과 수정 후 Pulse monitor AAC 실측, 최종 cargo 게이트
- `wayland-probe/{run-1798352317/{capture-test.log,event-test.log,ffprobe.json,wayland-capture.mp4},cargo-test.log,cargo-build.log,start_sway_only.sh,run_wayland_measure.sh,probe_once.sh}` — sway/wlroots wlr-screencopy 실제 Wayland 클라이언트 녹화·이벤트 프레임 실측, 최종 cargo 게이트
- `wayland-output/{run-1798357112/{capture-test.log,event-test.log,ffprobe.json,wayland-capture.mp4},cargo-test.log,cargo-build.log,start_sway_multi.sh,run_measure.sh,gate.sh}` — 다중 출력 Wayland 클라이언트의 PID 출력 선택·픽셀 검증·최종 cargo 게이트
- `wayland-ready/{run-1798358537/{pure-test.log,mixed-test.log,pure.mp4,mixed.mp4,outputs.json,sway.conf,sway.log,xvfb.log},cargo-test.log,cargo-build.log,start_sway_ready.sh,run_measure.sh}` — 지연 매핑 Wayland 창의 준비 대기·혼합 DISPLAY 세션 8초 지연 제거 실측, 최종 cargo 게이트
- `wayland-event-ready/{run-1798360392/{pure-test.log,mixed-test.log,outputs.json,sway.conf,sway.log,xvfb.log},cargo-test.log,cargo-build.log,start_sway_event.sh,run_measure.sh}` — Wayland 이벤트 감지기의 지연 창 준비 대기·정확한 출력 선택 실측, 최종 cargo 게이트
- `pubg-replay-tiebreak/{replay-loop-01.log..replay-loop-10.log,gate.log,cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,run_measure.sh}` — PUBG 리플레이 mtime 동률 결정적 tie-breaker·10회 반복·전체 cargo/npm 게이트
- `xwayland-mixed/{run-1798362309/{record-test.log,event-test.log,ffprobe.json,xwayland-window.mp4,outputs.json,sway.log,sway.conf},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,run_measure.sh,start_sway_xwayland.sh,prepare_xwayland.sh,debs/}` — `_NET_WM_PID` 없는 XWayland 창의 제목 기반 X11 연결·녹화/이벤트 실측·전체 cargo/npm 게이트
- `xwayland-dup-title/{probe-1798363446/{tree.json,xprop.txt,client-list.txt},run-1798363892/{record-test.log,event-test.log,ffprobe.json,xwayland-dup.mp4,sway.log,sway.conf},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,probe.sh,run_measure.sh}` — 중복 제목 XWayland 창의 WM_CLASS 인스턴스/클래스 판별·녹화/이벤트 실측·전체 cargo/npm 게이트
- `wayland-resize/{probe-1798364376/...,run-1798364730/{record-test.log,event-test.log,ffprobe.json,wayland-resize.mp4,sway.log,sway.conf,outputs.json},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,start_sway_resize.sh,run_measure.sh}` — Wayland 출력 모드 변경 중 녹화·이벤트 감지 연속성 실측·전체 cargo/npm 게이트
- `x11-window-resize/{probe-1798367097/...,probe2-1798367211/...,probe3-1798367339/...,run-1798367776/{record-test.log,event-test.log,ffprobe.json,x11-resize.mp4,sway.log,sway.conf,outputs.json},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,probe.sh,probe2.sh,probe3.sh,run_measure.sh}` — X11 창 크기 변경 시 x11grab 인코더/프레임 리더 재기동·RAM 버퍼 유지 실측·전체 cargo/npm 게이트
- `xwayland-hidden/{probe-1798369899/...,probe2-1798369964/...,run-1798370992/{record-test.log,event-test.log,ffprobe.json,x11-unmap.mp4,sway.log,sway.conf,outputs.json},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,probe.sh,probe2.sh,run_measure.sh}` — X11 창 unmap/remap 중 녹화·이벤트 감지 연속성 실측·전체 cargo/npm 게이트
- `wayland-output-reconnect/{probe-1798372540/...,probe2-1798372614/...,run-1798373209/{probe.out,client.log,sway.log},run-1798373696/{record-test.log,event-test.log,ffprobe.json,wayland-disable.mp4,sway.log,sway.conf,outputs.json},cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,gate.log,start_sway_reconnect.sh,run_measure.sh}` — Wayland 출력 disable/enable 중 녹화·이벤트 감지 연속성 실측·전체 cargo/npm 게이트
- `x11-window-recreate/{helper/main.c,start_sway_recreate.sh,run_measure.sh,gate.log,cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,run-1798375171/{record-test.log,event-test.log,ffprobe.json,x11-recreate.mp4,sway.log,sway.conf,outputs.json,window-id.txt}}` — X11 창 destroy/recreate 중 녹화·이벤트 감지 연속성 실측·전체 cargo/npm 게이트
- `wayland-output-move/{gate.sh,start_sway_move.sh,run_measure.sh,gate.log,cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,run-1798376542/{record-test.log,event-test.log,ffprobe.json,wayland-move.mp4,sway.log,sway.conf,outputs.json,wayland-info.txt}}` — Wayland 출력 간 창 이동 중 녹화·이벤트 감지 연속성 실측·전체 cargo/npm 게이트
- `x11-multi-window/{helper/main.c,start_sway_multi.sh,run_measure.sh,gate.log,pre-fix-cargo-no-run.log,pre-fix-1798378198/test.log,cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,run-1798378520/{record-test.log,event-test.log,ffprobe.json,x11-multi.mp4,sway.log,sway.conf,outputs.json,ids.txt}}` — 동일 PID X11 다중 창 중 메인 창 선택 실측·pre-fix 실패·전체 cargo/npm 게이트
- `wayland-multi-window/{helper/main.c,helper/xdg-shell-protocol.c,start_sway_multi.sh,run_measure.sh,gate.log,pre-fix-cargo-no-run.log,pre-fix-1798380368/test.log,cargo-no-run.log,cargo-test.log,cargo-build.log,npm-test.log,run-1798380587/{record-test.log,event-test.log,ffprobe.json,wayland-multi.mp4,sway.log,sway.conf,outputs.json,ready.txt}}` — 동일 PID Wayland 네이티브 다중 창 중 최대 창 출력 선택 실측·pre-fix 실패·전체 cargo/npm 게이트
- `linux-audio-pipewire-sink/{run_capture.sh,run_measure.sh,gate.sh,analyze_capture.py,gate.log,cargo-test.log,cargo-build.log,npm-test.log,pre-fix/{test.log,analysis.json,audio-capture.mp4},post-fix/{test.log,analysis.json,audio-capture.mp4}}` — Linux CPU 오디오 기본 출력 sink 전환 추적(pre-fix 무음→post-fix PipeWire fma→fmb 440 Hz 캡처, PulseAudio 회귀, 전체 cargo/npm 게이트)
- `wayland-audio-sink-switch/{run_capture.sh,run_measure.sh,gate.sh,analyze_capture.py,gate.log,cargo-test.log,cargo-build.log,npm-test.log,pre-fix/run-1798387437/{test.log,analysis.json,audio-capture.mp4},post-fix/run-1798387571/{test.log,analysis.json,audio-capture.mp4}}` — Wayland 캡처 중 PipeWire 기본 sink 전환 시 캡처 연결 재사용·파이프 종료 처리 실측·전체 cargo/npm 게이트
- `audio-sink-event-latency/{run_probe.sh,run_measure.sh,gate.sh,gate.log,cargo-test.log,cargo-build.log,npm-test.log,pre-fix-pipewire/run-1798390543/test.log,post-fix-pipewire/run-1798390592/test.log,post-fix-pulse/run-1798390621/test.log,post-fix-e2e/run-1798390635/{test.log,analysis.json,audio-capture.mp4}}` — `pactl subscribe` 이벤트 기반 sink 전환 감지(pre-fix 988ms 실패→post-fix 24ms PipeWire/PulseAudio 통과)와 Wayland E2E 회귀·전체 cargo/npm 게이트
- `linux-audio-sink-recreate/{run_probe.sh,gate.sh,cargo-no-run-pre.log,cargo-no-run-post.log,cargo-test.log,cargo-build.log,npm-test.log,pre-fix-pulse/run-1798392962/{test.log,analysis.json,audio-capture.mp4},pre-fix-pulse/run-1798393044/{test.log,analysis.json,audio-capture.mp4},post-fix-pipewire/run-1798393556/{test.log,analysis.json,audio-capture.mp4},post-fix-pulse/run-1798393578/{test.log,analysis.json,audio-capture.mp4},regression-monitor-pipewire/run-1798393651/test.log,regression-monitor-pulse/run-1798393676/test.log}` — Linux 기본 sink 제거·동명 재생성 시 `(null)` 거부·sink index/소실 감지·영상 전용 폴백 뒤 440 Hz 오디오 복구(pre-fix `(null).monitor` 오류 및 이름-only 무음→PipeWire/PulseAudio 통과)·전체 cargo/npm 게이트
- `linux-audio-server-restart/{run_probe.sh,restart_pulse.sh,gate.sh,cargo-test.log,cargo-build.log,npm-test.log,pre-fix/run2/{test.log,probe.log},post-fix/run1/{test.log,probe.log},regression-monitor-pulse/probe.log,regression-monitor-pipewire/probe.log,regression-recreate-pulse/{probe.log,audio-capture.mp4}}`
- `x11-hidden-multi-window/{run_probe.sh,helper/main.c,helper/x11-hidden-multi-window,gate.sh,cargo-test.log,cargo-build.log,npm-test.log,pre-fix/run1/{test.log,probe.log},post-fix/run1/{test.log,probe.log,hidden-multi.mp4},regression-xwayland-multi/run1/{test.log,x11-multi.mp4}}`
- `xwayland-pidless-hidden/{gate.sh,run_probe.sh,start_sway.sh,helper/main.c,helper/xwayland-pidless-hidden,pre-fix/run2/{test.log,probe.log,ids.txt,ready.txt,pressure-before.txt,pressure-after.txt,xvfb.log,xfwm4.log},post-fix/run2/{test.log,probe.log,ids.txt,ready.txt,pressure-before.txt,pressure-after.txt,xvfb.log,xfwm4.log,pidless-hidden.mp4},regression-dup-title/run1/{test.log,dup.mp4},cargo-test.log,cargo-build.log,npm-test.log}`
- `xwayland-sway-window-id/{gate.sh,run_probe.sh,start_sway.sh,helper/main.c,pre-fix/run2/{test-1.log,test-2.log,capture-1.mp4,ids-1,ids-2,sway.log,sway.conf},post-fix/run1/{test-1.log,test-2.log,capture-1.mp4,ids-1,ids-2,sway.log,sway.conf},post-fix/reg3/{test-1.log,test-2.log,capture-1.mp4,sway.log,sway.conf},gate-cargo-test.log,gate-cargo-build.log,gate-npm-test.log,cargo-test.log,cargo-build.log,npm-test.log}`
- `xwayland-sway-window-set/{gate.sh,run_probe.sh,start_sway.sh,helper/main.c,pre/r1/{test-1.log,test-2.log,capture-1.mp4,ids-1,ids-2,sway.log,sway.conf},post/r1/{test-1.log,test-2.log,capture-1.mp4,ids-1,ids-2,sway.log,sway.conf},post/reg3/{test-1.log,test-2.log,capture-1.mp4,sway.log,sway.conf},gate-cargo-test.log,gate-cargo-build.log,gate-npm-test.log,cargo-test.log,cargo-build.log,npm-test.log}` — 같은 PID PID-less 다중 창 + 타 PID decoy에서 sway window id 순위 선택(pre 0/1 실패→post 1/0, 3.28 회귀 1/0, 전체 cargo/npm 게이트)
- `multi-monitor-roi/{gate.sh,start_sway_roi.sh,run_probe.sh,probe_tree.sh,helper/{roi_window.c,roi-window},run3/outputs.json,pre-fix/r2/test-1.log,post-fix/r4/test-1.log,reg-move/{run_measure.sh,run_event_and_gates.sh,run-1798412210/{record-test.log,ffprobe.json,wayland-move.mp4},event-1798413668/event-test.log},cargo-test.log,cargo-build.log,npm-test.log}` — sway headless 2출력(1600×900@0,0 + 1280×720@1600,0 scale 2) 네이티브 Wayland 480×270 창 킬피드 ROI 매핑 pre 0/1→post 1/0 실측, 3.19 출력 이동 회귀, 최종 게이트
- `fractional-scale-rot/{gate.sh,start_sway.sh,run_probe.sh,helper/{roi_window.c,roi-window},bounds/{rot90,rot180,rot270,fs15}.log,pre-fix/rot90/test-1.log,final/{rot90,rot180,rot270,rot0,fs15}/{test-1.log,sway.conf,outputs.json,gate.log},cargo-test.log,cargo-build.log,npm-test.log,npm-build.log}` — Wayland 출력 transform 90/180/270 및 fractional scale 1.5 킬피드 ROI 실측(pre rot90 0/1→post 회전 3종 1/0·scale 1.5 1/0), 최종 게이트
- `wayland-roi-center-offscreen/{gate.sh,start_sway.sh,run_probe.sh,helper/{roi_window.c,roi-window},pre/{test-1.log,run.out,outputs.json,sway.conf,sway.log},post/{test-1.log,outputs.json,sway.conf,sway.log},reg-{offscreen,rot90,fs125}/{test-1.log,outputs.json,sway.conf,sway.log},cargo-test.log,cargo-build.log,npm-test.log,npm-build.log}` — Wayland 하단 경계 partially offscreen에서 CENTER_ROI가 화면 밖이어도 가시 FEED_ROI 킬피드 감지(pre 0/1→post 1/0·headshot), 좌측 offscreen·rot90·fractional scale 1.25 회귀 각 1/0·전체 게이트
- `wayland-roi-right-edge/{gate.sh,start_sway.sh,run_probe.sh,helper/{roi_window.c,roi-window},pre-run.out,post-run.out,reg-*-run.out,right50-run.out,cargo-test.log,cargo-build.log,npm-test.log,npm-build.log}` — Wayland 우측 경계 partially offscreen에서 부분 가시 CENTER_ROI 배너 감지(33%·50% 가시), pre 0/1→post 1/0와 왼쪽·하단·rot90·scale 1.25 회귀, 전체 cargo/npm 게이트
- `wayland-roi-reseed/{gate.sh,start_sway.sh,run_probe.sh,probe_geometry.py,helper/{roi_window.c,roi-window},pre-run.out,cargo-test.log,cargo-build.log,npm-test.log,npm-build.log}` + `wf-reseed-{pre,post-3,post-move,post-resize,reg-offset}/` — Wayland 게임 중 창 이동·리사이즈·전체화면 전환 시 PUBG ROI 재시드(pre 실패→post 3종 통과) 실측·회귀·전체 cargo/npm 게이트
- `wayland-transform-reseed/{gate.sh,gate-final.log,cargo-test.log,cargo-build.log,npm-test.log,npm-build.log}` + `run-{pre1,fx1,fx2,rg-nmove,rg-nresize,rg-rot90,rg-flip90}/` — flipped-90 출력의 빠른 mid-session ROI 재시드(pre 실패→post 통과)와 unrotated·static 회귀, 전체 cargo/npm 게이트
- `tauri-app/run9/{probe_preview.sh,probe.log,cache-cold.txt,cold-analysis.json,warm-analysis.json,cold-settled-analysis.json,warm-settled-analysis.json,cold-loaded.png,warm-loaded.png}` — 최종 Tauri WebKitGTK 미리보기 cold/warm 픽셀 통계 실측
- `tauri-app/run4/editor-settled.png` — 미리보기 수정 전 프레임 미렌더링 기준 캡처
- `final-cargo-test.log`, `final-npm-test.log`, `final-npm-gate.log`, `cargo-test.log`, `npm-test.log`, `npm-build.log`, `check.log` — 이전 회차 로그(현재 기준 수치는 위 최종 로그 사용)

## 6. 남은 한계 (미검증으로 명시)

- 실제 PUBG + BattlEye 라이브 경기에서의 프로세스 감지/화면 캡처/이벤트 감지/자동 저장은 이 호스트에서 실행하지 못했다.
- Windows/macOS 실기 런타임, Windows NSIS 패키지, 실제 GPU 인코더 경로는 미검증이다.
- 실제 Oracle `fullmoon.ink` 업로드, DB 저장, 실제 Discord webhook 전송은 미검증이다(순수 v2 검증기 + 로컬 HTTP E2E까지만 검증).
- UI E2E 40화면은 headless Chromium + MockCore다. 패키징 Tauri WebKitGTK 실창은 클립 편집기 select 닫힘·팝업 테마와 캐시 Blob 프록시 미리보기 재생의 두 경계만 검증했으며, 오디오 청취·시킹 프레임 정확도·전체 화면·Windows/macOS WebView 실측은 아니다.
- 리플레이 파일과 현재 경기의 매칭은 최신 로컬 리플레이 파일 기준이며 mtime 동률 시 경로 순으로 결정적으로 정렬한다. 실제 PUBG 리플레이 파일 생성 시점/여러 경기 연속 플레이에 대한 실기 검증은 미검증이다.
- Linux CPU 경로 출력 오디오는 Xvfb + 격리 PulseAudio/PipeWire null sink(`fma`→`fmb` 전환, `fma` 제거→동명 재생성)에서 440 Hz 소스를 실제 MP4로 재생해 검증했고, 3.25에서 격리 PulseAudio 서버 SIGKILL 재시작 후 `pactl subscribe` 재연결(17 ms 전환 감지)을 검증했다. 실제 PUBG/Proton/BattlEye 라이브 경기 출력·물리 장치 교체·Bluetooth·WirePlumber 정책·PipeWire 서버 재시작·Wayland 다중 출력/창 이동과 sink 전환 동시 발생·Windows/macOS 오디오는 미검증이다. `pactl subscribe` 이벤트 스트림을 사용할 수 없거나 서버 재시작으로 재연결하는 동안 1초 폴백 지연이 남는다.
- Wayland 캡처는 sway/wlroots `zwlr_screencopy_manager_v1`만 구현·실측했으며, GNOME/KDE xdg-desktop-portal ScreenCast, 실제 GPU DRM render node, XWayland 혼합 세션, PUBG/Proton/BattlEye 실제 Wayland 경기·Wayland 게임 FPS는 미검증이다. 이 호스트에서는 `xdg-desktop-portal-wlr` ScreenCast가 render node 권한/DMA-BUF 부재로 `Start` response=2로 거부됐다. Wayland 캡처는 창 단위가 아니라 출력 전체를 읽으며, sway IPC로 PID 출력을 선택하고 녹화·이벤트 감지 모두 창 매핑을 기다리며, sway 외 compositor나 PID/출력명이 없으면 첫 출력으로 폴백한다. 동일 PID 네이티브 Wayland 다중 창에서는 최대 면적 visible view의 출력을 결정적으로 선택한다(640×360 메인 vs 120×80 오버레이, 2출력 실측). `_NET_WM_PID` 없는 XWayland 창은 레포 밖에 추출한 Xwayland 24.1.6 + sway headless에서 제목 + `WM_CLASS` 인스턴스/클래스 판별로 검증했고, Xvfb+xfwm4에서 동일 제목·동일 `WM_CLASS` 후보 2개 중 viewable 우선→면적→낮은 id 순으로 메인 창을 선택한다(800×600 최소화 vs 400×300 viewable, 3.27). 서로 다른 PID가 같은 제목·`WM_CLASS`를 공유하는 XWayland 중복 창은 sway IPC의 PID별 고유 X11 `window` ID를 우선해 정확히 선택한다(720×405 decoy vs 480×270 target, 3.28). 같은 PID가 PID-less 창 2개(480×270 메인·240×135 오버레이)를 가진 상태에서 타 PID 720×405 decoy가 같은 제목·`WM_CLASS`를 공유해도 sway X11 `window` ID 집합을 viewable 우선→면적→낮은 id로 순위 매겨 메인 창을 선택한다(3.29, pre `selected=0x600001` decoy→post `selected=0x400001` target). 실제 XWayland 최소화 중복 창·다중 창 동시 발생·Xorg 등 데스크톱 X11 서버·실제 PUBG/Proton/BattlEye Wayland 경기는 미검증이다. 출력 모드 변경(1024×576→800×600), sway headless 출력 disable/enable, 2출력 간 창 이동 중 녹화·이벤트 감지 연속성은 검증했으며, 출력 소속 확인 1초 폴링 지연·실제 PUBG의 전체화면↔창모드·HDR/색공간 변경·물리 출력 hotplug/제거·재연결은 미검증이다.
- Wayland 이벤트 ROI는 sway 논리 `rect` 비율을 버퍼 방향으로 변환하고 창의 upright HUD 축으로 샘플링한다. 3.30에서 오프셋·scale 2(pre 0/1→post 1/0), 3.31에서 transform 90/180/270(buffer bbox `920,160..1189,639`/`640,360..1119,629`/`90,80..359,559`, content `{230,40,68,120,90}`/`{160,90,120,68,180}`/`{23,20,67,120,270}`, 각 `detected=Some("headshot")`)와 fractional scale 1.5(target `1920×1080`, 1/0)를 검증했고, 3.32에서 flipped/flipped-90/flipped-180/flipped-270(bbox `640,90..1119,359`/`920,80..1189,559`/`160,360..639,629`/`90,160..359,639`, content `{160,23,120,67,0}`/`{230,20,68,120,90}`/`{40,90,120,68,180}`/`{23,40,67,120,270}`+`flipped=true`, 각 1/0·`detected=Some("headshot")`)을, 3.33에서 logical (-240,90) partially offscreen 창의 미클리핑 content `{x:-60,y:23,w:120,h:67}`와 headshot 보존(1/0)을, 3.34에서 logical (160,640) 하단 경계 partially offscreen 창(FEED_ROI `{120,161,39,19}` 가시·CENTER_ROI offscreen)의 headshot 보존(1/0)과 반대 상단 crop 단위 테스트를, 3.35에서 logical (1120,90) 우측 경계 partially offscreen 창(창 왼쪽 33% 가시, FEED_ROI offscreen·CENTER_ROI `{309,45,11,20}`)의 red 배너 Kill 검출(pre 0/1→post 1/0)과 50% 가시 배너(1/0) 및 왼쪽·하단·rot90·scale 1.25 회귀(각 1/0)를, 3.36에서 게임 중 창 이동·리사이즈·전체화면 전환 시 ROI 재시드(pre `duplicates=["headshot","kill"]`→post 3종 `duplicates=[]`·`restarts=0`·`reseed_ms=41/41/44`·새 이벤트 headshot)를, 3.37에서 flipped-90 출력의 빠른 mid-session move 재시드(pre `duplicates=["headshot","kill"]`→post `duplicates=[]`·`restarts=0`·`reseed_ms=43`·`reseed_delay_ms=850`·새 이벤트 headshot, unrotated move/resize·static rot90/flipped-90 회귀 각 1/0)를 검증했다. 실제 PUBG/Proton/BattlEye Wayland, 물리 모니터 회전·hotplug, 1.25 외 fractional scale(1.5는 3.31), XWayland/Xorg 다중 모니터, flipped-90 외 transform 동적 재시드, 우측+상하 동시 경계 crop, GNOME/KDE 포털은 미검증이다. X11 `x11grab -window_id`는 창 단위 캡처라 기존 ROI를 유지한다.
- Wayland 캡처 중 Linux 기본 출력 sink 전환은 sway headless 1출력 + PipeWire null sink(`fma`→`fmb`)에서 캡처 연결 재사용(`connections=1`)과 440 Hz AAC 캡처(5 segments)를 검증했다. 다중 출력/창 이동과 sink 전환 동시 발생, 실제 PUBG/Proton/BattlEye Wayland, 물리 장치 교체·Bluetooth·WirePlumber 정책, GNOME/KDE 포털 Wayland는 미검증이다.
- Linux 기본 출력 sink 변경은 `pactl subscribe` 서버 이벤트로 감지해 PipeWire/PulseAudio에서 모두 검증했고(3.23 pre-fix 988 ms→24 ms; 3.24 회귀 PipeWire 46 ms·PulseAudio 20 ms; 3.25 서버 재시작 후 17 ms), `(null)`·sink index·소실 감지로 동명 재생성 시에도 영상 전용 폴백 뒤 440 Hz 오디오를 복구한다. `pactl subscribe`가 EOF를 내면 200ms→1s 백오프로 재연결하며, 이벤트 스트림이 없는 서버에서는 1초 폴백을 유지한다. 실제 PUBG/Proton/BattlEye·물리 장치 교체·Bluetooth·WirePlumber 정책·PipeWire 서버 재시작은 미검증이다.
- X11/XWayland 창 캡처는 `_NET_WM_PID` 없는 창을 제목+`WM_CLASS`로 찾고, 서로 다른 PID가 같은 제목·클래스를 공유하면 sway IPC의 PID별 고유 X11 `window` ID를 우선하며(720×405 decoy vs 480×270 target, 3.28), 동일 PID 다중 창에서는 viewable 우선→최대 면적 순으로 선택한다(636×333 메인 vs 116×53 오버레이 실측). 같은 PID의 PID-less 창 2개와 타 PID decoy가 같은 제목·`WM_CLASS`를 공유해도 sway IPC X11 `window` ID 집합을 같은 순위로 정렬해 메인을 고른다(3.29). 800×600 최소화(비-viewable)·`_NET_CLIENT_LIST` 유지 창이 있어도 400×300 viewable 메인 창을 선택해 녹화한다(3.26). 창 크기 변경·unmap/remap·destroy/recreate 시 x11grab 인코더/프레임 리더를 재기동해 RAM 버퍼를 유지한다(396×173→596×273, `xdotool windowunmap`→`windowmap`, SIGUSR1 destroy→200ms→recreate 실측). Xorg 실서버, 드래그 중 연속 리사이즈, 기록 중 실제 창관리자 최소화 버튼·복원, `_NET_WM_PID` 없는 창의 재생성 및 실제 PUBG 전체화면↔창모드 전환은 미검증이다.
