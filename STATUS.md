# fullmoon-clips (Fullmoon Client 클립 기능 100% 완성)
- 시작: 2026-12-26 00:40 KST
- 워크스페이스: /mnt/ssd120/lane-fullmoon-clips (symlink: /home/person/lane-workspaces/fullmoon-clips)
- 브랜치: feat/clips-complete (base: origin/feat/clips-next @ cc4548b)
- 증거 디렉터리(git 밖): /mnt/ssd120/evidence/fullmoon-clips
- 빌드 타겟(root / 보호): CARGO_TARGET_DIR=/mnt/ssd120/build/cargo-target, npm_config_cache=/mnt/ssd120/build/npm-cache

## 절대 퀄리티 하한선 (상장사 9/10 기준)
세팅 → 캡처 → 이벤트 감지 → 수동/자동 클립 제작 → 고효율 압축 → 게임 프레임 영향 극단적 최소화 → 디스코드 & 클립 SNS 연동까지 대형 상장사 제품으로 10명 중 9명 이상이 동의할 완성도.
- 1순위: 사용의 간편성 (원클릭, 제로 세팅, OBS 등 기술 용어 비노출, 자동 복구)
- 2순위: 게임 성능 영향 극단적 최소화 (하드웨어 인코더 우선, RAM 리플레이 버퍼, 게임 중 백그라운드 인코딩 유예/저우선순위) + 깔끔하고 아름다운 UI/UX (풀문 디자인 시스템 일관성, 다크/라이트, 한/영 i18n, 인앱 프리뷰·트리밍·공유 플로우)

## 마일스톤 체크리스트 (체크는 실측 통과 항목만, 미검증은 명시)
- [x] M1. 제로 세팅 & Invisible 녹화 엔진
  - [x] portable OBS 프로비저닝·격리·자동 복구·게임 실행/종료 연동·에러 UX — Linux Xvfb 실측, cargo 90 통과/2 제외, Windows x64 ZIP SHA-256 고정 (`f705ab1`)
  - [x] 첫 프레임 검증 — M1 Xvfb 경로는 검은 화면이었고 M2 보완(`f320e82`)에서 실제 Minecraft X11 창 프레임 캡처로 통과
  - [x] Windows/macOS: 기존 설치 사용 경로 컴파일 통과 (`cargo test`, `tsc`)
  - [ ] Windows 트레이·설치본/NSIS 및 macOS 런타임 실측 (미검증)
- [x] M2. 게임 성능 영향 극단적 최소화
  - [x] GPU 인코더 자동 탐색 NVENC/AMF/QSV/VideoToolbox/VA-API → x264 폴백 — 5개 프로브 실제 실행, 전부 불가 → `obs_x264` 기록
  - [x] RAM 리플레이 버퍼 — 실제 Minecraft 26.1.2 X11 창 PID 지정 → RAM → 무재인코딩 MP4 7.000초/1,386,113 B + 썸네일 육안 확인 (`m2-x11.log`, `f320e82`)
  - [x] 게임 활성 시 백그라운드 인코딩 유예·스레드 제한 — `obs_x264`, 2 threads/720p30 로그 확인, 지연 처리 UI 문구 (`143de68`)
  - [ ] 실 GPU 인코더 가속 실측 (호스트에 하드웨어 인코더 없음 — 미검증)
  - [x] 게임 FPS 영향 수치 — 실제 Fabric 26.1.2 클라이언트(640×360, 로컬 Paper 평지) + 프로덕션 `xreplay`/`obs_x264` 경로 A/B/A 실측: 기준 64.32 fps → 캡처 64.16 fps(중앙값 67, 직접 −0.25%) → 회복 68.08 fps, 부하 드리프트 보정 앞뒤 기준 평균 66.20 fps 대비 **−3.08%**, 전 구간 `throttle=NONE` (`5575731`, `fps-summary.json`, `fps-method.txt`)
  - [x] Linux CPU 경로(xreplay) 오디오 — `pactl get-default-sink` 모니터 소스 → ALSA `default` 순 0.25초 ffmpeg 프로브 후 1초 TS 세그먼트에 AAC 48 kHz 스테레오 128k 동시 기록, 장치가 없으면 무음(비디오 전용) 자동 폴백. 실제 Fabric 26.1.2 클라이언트 + 로컬 Paper 사본을 격리 ALSA loopback(`snd-aloop`)으로 연결해 15.000초 1280×720 H.264 + AAC 48 kHz 스테레오 15.041초 클립 실측(max −28.3 dB, mean −45.6 dB, −60 dB 무음 구간 없음) (`58f4275`, `audio-summary.txt`, `audio-clip.mp4`)
  - [x] PulseAudio 모니터 소스 경로 — `pactl get-default-sink`(2초 타임아웃) → `<sink>.monitor` 후보를 실제 PulseAudio 17.0(격리 XDG_RUNTIME_DIR, `module-null-sink sink_name=fullmoon_test` 기본 싱크)에서 실측: `pulse:fullmoon_test.monitor` 발견, 실제 Minecraft 클립 오디오를 싱크로 재생해 모니터에서 `ffmpeg -f pulse` 48 kHz 스테레오 캡처 mean −49.6 dB / max −36.0 dB (`2ee2617`, `pulse.log`)
  - [x] PipeWire(pulse 호환) 모니터 경로 — PipeWire 1.4.2 + pipewire-pulse + WirePlumber 0.5.8(격리 XDG_RUNTIME_DIR, `module-null-sink sink_name=fullmoon_test` 기본 싱크)에서 서버 `PulseAudio (on PipeWire 1.4.2)`, `pulse:fullmoon_test.monitor` 발견·실제 Minecraft 클립 오디오 48 kHz 스테레오 캡처 mean −50.8 dB / max −37.2 dB. 세션 매니저 없는 pipewire-pulse가 `pactl get-default-sink`로 `@DEFAULT_SINK@` 토큰을 반환해 가짜 `<token>.monitor`를 만들던 결함을 거부하도록 수정 (`59b97ad`, `pw.log`, `pw-no-session-manager.txt`)
  - [x] 마이크가 기본 소스인 데스크톱 — 격리 PulseAudio 17.0에서 기본 소스 `fullmoon_mic`(널 소스) + 기본 싱크 `fullmoon_test`(널 싱크), 클라이언트 ALSA 설정 `pcm.!default { type pulse }`(데스크톱 `~/.asoundrc`와 동일)에서 기본 소스가 마이크여도 `pulse:fullmoon_test.monitor`만 선택해 실제 Minecraft 클립 오디오 캡처 mean −52.5 dB / max −36 dB, ALSA default(→pulse 기본 소스) 경로는 −91 dB 무음. Pulse 호환 서버가 응답하면 모니터 실패 시 ALSA default로 폴백하지 않고 비디오 전용 유지(스텁 pactl 주입 실측) (`7cee73a`, `mic.log`, `mic-fault.log`)
  - [x] pactl 없는 순수 PipeWire(WirePlumber) 모니터 경로 — `pipewire-pulse`는 `pulseaudio-utils`를 Suggest만 하므로 pactl이 없는 데스크톱에서는 `pw-dump`의 WirePlumber `default` 메타데이터 `default.audio.sink`(JSON 객체·JSON 문자열 두 형태)에서 기본 싱크를 읽는다. Pulse 호환 서버가 응답하면(둘 중 하나라도) 모니터가 없을 때 ALSA `default`로 폴백하지 않고 비디오 전용을 유지한다. 격리 PipeWire 1.4.2 + pipewire-pulse + WirePlumber 0.5.8, PATH에 ffmpeg·pw-dump만 둔(pactl 부재 확인) 상태에서 프로덕션 `audio_input()`이 `pulse:fullmoon_test.monitor` 발견·실제 Minecraft 클립 오디오 48 kHz 스테레오 캡처 mean −50.8 dB / max −37.2 dB (`a73bbf5`, `wp.log`, `wp-run.log`, `wp-summary.txt`)
  - [x] Wayland 세션 경계 — Wayland 전용 세션(`WAYLAND_DISPLAY` 있고 `DISPLAY` 없음)에서 `xreplay::record()`가 X11 창 탐색 루프에서 무한 대기하던 결함을 수정: `require_display()`를 창 탐색 앞으로 옮겨 즉시 `Wayland screen capture is not supported; X11 (XWayland) display required` 오류로 거부(X11 세션·표시 없는 경우 동작은 기존과 동일, 단위 테스트로 고정). 격리 Weston 14.0.2(headless, socket `wayland-test`) + PipeWire 1.4.2 + pipewire-pulse + WirePlumber 0.5.8 세션(기본 싱크=널 싱크 `fullmoon_test`, 기본 소스=무음 마이크 스탠드인, PATH에 ffmpeg·pw-dump만)에서 프로덕션 `audio_input()`이 `pulse:fullmoon_test.monitor` 선택·캡처 mean −50.8 dB / max −37.2 dB, Pulse 기본 소스(마이크 스탠드인) −91 dB 무음으로 폴백 없음 실측 (`802f7f3`, `wayland.log`, `wayland-run.log`, `wayland-summary.txt`). Wayland 화면 캡처(포털/PipeWire screencast)는 여전히 미지원
  - [x] Wayland 화면 캡처 차단 근거와 사용자 안내 — Wayland 화면 캡처(포털 ScreenCast/PipeWire screencast)는 미지원으로 남기고 차단 근거를 실측: `xdg-desktop-portal` 패키지·바이너리 없음(세션 D-Bus에 ScreenCast 포털 없음), 격리 Weston 14.0.2 headless 글로벌에 `weston_capture_v1`만 있고 wlroots `zwlr_screencopy_manager_v1` 없음, 설치된 ffmpeg 입력 장치에 PipeWire 비디오 입력 없음(`x11grab`·`kmsgrab`뿐), 포털 ScreenCast는 대화형 동의 선택기라 PID로 JVM 창을 지정하는 현재 모델과 불일치. 상태 문구를 `clips.wayland`(ko/en)로 분리해 네트워크·권한 오해를 없애고 캡처 토글을 비활성화했으며 clips 계약 테스트·단위 테스트(`status_message`, `wayland_only`)로 고정. headless Chromium ko-dark·en-light 렌더 실측(안내 문구 표시·버튼 disabled·페이지 오류 0) (`b0e95de`, `wayland-capture-run.log`, `wayland-ux.log`, `wayland-ux/`)
  - [ ] Wayland 화면 캡처 (미지원 — 차단 근거·안내 UX는 실측 완료 `b0e95de`)
- [x] M3. 마인크래프트 이벤트 감지 & 자동/수동 클립 제작
  - [x] Fabric i3/mod 이벤트 브리지(킬·클러치·보스·카지노·희귀 드롭·도전과제·사망·하이라이트), 쿨다운/중복 방지, 클럭 스큐 안전 타임라인 마커, 포스트롤 저장, 인게임 토스트/단축키 — Gradle 29 suite 247 테스트, cargo 92 통과/2 제외 (`2d45759`, `m3-gradle.log`, `m3-cargo.log`)
  - [x] 서버 notice → 클립 저장 → 인게임 토스트 왕복 — 로컬 실제 Paper 26.1.2 `fullmoon:v1` fixture(`boss_kill:fullmoon-clips-e2e`) → 실제 Fabric 26.1.2 dev client → Launcher `real_event_roundtrip`(ignored) → 실제 X11 캡처·자동 저장·`boss` 마커(offset 27.081s, end-3.002s)·`saved` 회신 → 클라이언트 `SystemToast` "클립을 저장했어요." 육안 확인 (`b0acff8`, `m3-roundtrip.log`, `m3-roundtrip-cargo.log`, `m3-roundtrip-toast.png`, `m3-roundtrip-clip.mp4`)
  - [ ] 실제 PvP 킬·프로덕션 보스 플러그인 이벤트 매핑 (로컬 Paper fixture notice 왕복만 실측 — 미검증)
- [x] M4. 고효율 압축 & 인앱 트리밍/편집
  - [x] 구간 트리밍, 타임라인 이벤트 마커, 썸네일, 8/10/25/300 MB 자동 맞춤 2-pass, `+faststart`, 업로드 확정 전 마스터 보존 — `m4-real` 30초/5,838,913 B, `m4-trim` 4개 상한 byte equality, `m4-full` 8/10 MB 2-pass 각 1,205,546 / 1,205,538 B, `m4-ssim` SSIM All 0.997432 (`019faa5`)
  - [x] H.264/HEVC/AV1 스마트 프리셋 인자 생성 — cargo `codec_quality_and_audio_flags_are_emitted` 통과
  - [x] HEVC/AV1 실제 인코딩 용량·화질 실측 — `clips_export` 프로덕션 경로로 29초 실클립을 HEVC·AV1 × 8/25/300 MB 6회 인코딩: HEVC `hvc1` All 0.994706 (82.1 kbps/29초 = 297,588~297,628 B), AV1 `av01` All 0.997496 (31.8~31.9 kbps = 115,204~115,506 B), 6개 모두 `+faststart`·썸네일·인덱스 등록·원본 byte equality (`codec-real.log`, `codec-measure.log`, commit `6fa1db8`)
  - [ ] 격전 장면 소재 (Minecraft 시작 화면만 측정)
- [x] M5. 디스코드 & 클립 SNS 연동
  - [x] 원클릭 토큰 연결, 재시도 가능한 업로드 큐·진행률 UI, `game: "minecraft"` 메타/이벤트, 디스코드 공유/링크 복사, SNS v2 계약 정합 — cargo 96 통과/4 제외, npm 47/47, `m5-post.log` 401→413→503→201 10.74초, `m5-contract.log` `validateMeta`/`sniffVideo`/`sniffImage` (`be1062e`)
  - [x] 413 시 상한 축소 재시도, 재시작 시 자동 재게시 금지, 매 시도 재인코딩 + 마스터 매회 byte equality (`m5-post.log`)
  - [x] OS 보안 저장소 (Linux) — `credential_in` 분리·토큰 형식 검증을 blocking keyring 밖으로 이동, gnome-keyring 48.0 비공개 D-Bus·격리 XDG_DATA_HOME에서 store→read→잘못된 토큰 거부→replace→clear→None 왕복 실측. 실제 사용자 키링 sha256 불변, 격리 저장소 평문 토큰 0건, 키링 파일 0600 (`19da64b`, `keyring.log`, `keyring-cargo.log`, `keyring-proof.txt`)
  - [ ] Windows/macOS OS 보안 저장소, 실서비스 인증·게시, Discord 실전송 (로컬 v2 검증 서버·복사 후 사용자 선택 — 테스트 대상 아님)
- [x] M6. 대형 상장사급 UI/UX 마감 & 실측 검증 — 아래 "M6 최종 검증" 참조
  - [x] `cargo test` / `npm test` / `npm run build` / i3 mod Gradle 전수 통과 (`m6-final-*.log`, 2026-12-26 16:04 KST)
  - [x] headless Chromium 68장(17상태 × ko/en × dark/light, 1280×820) 자동 검사 68/68 통과 + 육안 최종 확인 (`m6.log`, `m6/`)
  - [x] FFmpeg 실제 인코딩·용량·화질 실측(`m4-*`), mock + 실제 코어 파이프라인 E2E 업로드 16회 (`m6.log`)
  - [ ] Windows/macOS UI 렌더링·패키징·보안 저장소, 실 GPU 인코더, 실서비스/Discord 인증 (호스트·범위 밖)

## 검증 기록 (증거는 위 외부 디렉터리)
- M1 f705ab1 · Windows x64 ZIP SHA-256 고정, 게임 연동, 격리 프로필·재시작, 한국어/영어 UX. m1-cargo 90 통과/2 명시적 제외, npm 45/45, Vite 2.63초. Debian 30.2.3 Xvfb 창 테스트: 실제 저장 7.402667초 / 4,573,321 B, **검은 화면**으로 프레임 검증 실패. Windows 트레이/설치·macOS 미검증. Linux와 macOS는 기존 설치 사용.
- M2 143de68 · m2-cargo 91 통과/2 제외, npm 45/45, Vite 7.65초. FFmpeg 5개 하드웨어 프로브 모두 불가 → obs_x264, 2 threads/720p30 실제 로그 확인. Minecraft 26.1.2 llvmpipe에서도 7.3초 파일은 검은 영상. 당시 GPU 및 플레이 FPS 미측정(후속 `5575731`에서 Linux CPU 경로 FPS 실측).
- M2 보완 f320e82 · m2-x11.log: 실제 Minecraft 26.1.2 시작 화면, X11 창 PID 지정 → RAM → 무재인코딩 MP4 → 썸네일. 7.000초/1,386,113 B, clip-94d474…jpg 육안 확인. Linux CPU 경로는 무음, Wayland 미지원.
- M3 2d45759 · Gradle test jar 247건/24초, 번들 교체. cargo 92 통과/2 제외(중복·쿨다운·마커 포함), npm 45/45, Vite 4.24초. 사망/회복·번역 이벤트와 승인된 서버 notice ID 기반. 실제 PvP·서버 notice 매핑과 토스트 왕복은 미검증.
- M4 019faa5 · cargo 93 통과/3 제외, npm 45/45, Vite 4.22초. m4-real: Minecraft 30초/5,838,913 B. m4-trim: 실제 6초 H.264 4개 상한 모두 통과, 원본 byte equality 확인. m4-full: 29초 8/10 MB 2-pass 결과 각각 1,205,546 / 1,205,538 B. 게임 시작 화면 소재이며 격전 장면 아님.
- M4 화질 추가: m4-ssim.log · 29초 25 MB 상한(509,764 B)과 같은 구간 원본 비교 SSIM All 0.997432. 시작 화면 한정.
- M5 `be1062e` · m5-cargo 96 통과/4 제외, npm 47/47, Vite 1.39초. m5-post.log + m5-contract.log: 실제 Minecraft 원본 복사본과 테스트 마커, 1~4초 선택 → 매 시도 재인코딩 → 로컬 HTTP → SNS v2 clipsCore.ts validateMeta/sniffVideo/sniffImage. 401→413→503→201 총 10.74초, 각 MP4 100,676 B + JPEG 23,126 B, offsetS 2→1, 원본 매회 byte equality. UI 큐는 명시적 재시도(413 시 상한 축소), 재시작 시 자동 재게시 금지. OS 보안 저장소·실서비스 인증/게시 및 Discord 실전송은 테스트 대상 아님. Discord 버튼은 복사 후 채팅을 열며 전송은 사용자 선택.

## M6 최종 검증 (2026-12-26 16:04 KST, commit 808070d 기준)
- 코드 마감 `808070d` · `fix(clips): finish M6 polish with accessible contrast, dock layering and friendly copy`
  - 라이트/다크 대비 하한: `--text-3`, 상태 배지(`--success`/`--warning`/`--danger`/`--info`), `--accent-fill-hover`, `--danger-fill(-hover)`, dock warn/busy/running 잉크 — WCAG AA 4.5:1 이상으로 조정
  - 레이아웃: 콘텐츠 화면은 dock을 flex 흐름에 두어 마지막 카드·큐·다이얼로그를 가리지 않고, Play 화면만 floating 유지. 모달이 열리면 dock 숨김. `.modal`은 뷰포트 안에 제한하고 `.modal-body`만 내부 스크롤
  - 카피: 원시 코어 에러(`errText`) 노출 제거 → `clips.loadError/settingsError/openError/revealError/deleteError` 현지화 문구. 코덱 라벨·자동 저장 라벨을 사전으로 이동, 영어 사전에 남아 있던 한글(`클라이언트 연결`) 제거
  - 회귀 테스트 9개 추가: npm test 47 → 56 (대비 5, 레이어링 3, 카피 1)
- 전수 테스트 (모두 exit 0, 로그는 `/mnt/ssd120/evidence/fullmoon-clips/`)
  - `cargo test` (`CARGO_TARGET_DIR=/mnt/ssd120/build/cargo-target`) — **96 passed, 0 failed, 4 ignored** (`m6-final-cargo.log`)
  - `npm test` — **56 tests, 56 pass, 0 fail** (`m6-final-npm-test.log`)
  - `npm run build` (`tsc --noEmit && vite build`) — 81 modules, **1.87초**, 경고 없음 (`m6-final-build.log`)
  - i3/mod `./gradlew cleanTest test jacocoTestReport` — **29 suites, 247 tests, 0 failures, 0 errors, 0 skipped**, BUILD SUCCESSFUL 17초 (`m6-final-gradle.log`)
- UI/UX 실측 (`m6.mjs`, `m6.log`, `m6/`)
  - 17상태(01-empty, 02-preparing, 03-active, 04-settings, 05-gallery, 06-small, 07-player, 08-trim, 09-connect, 10-public, 11-queue, 12-progress, 13-401, 14-413, 14-503, 15-done, 16-discord) × ko/en × dark/light = **68장** 1280×820 PNG (`m6/`), 재촬영 15:25~15:29 KST
  - 자동 검사 68/68, `STATS {"screenshots":68,"checks":68,...}` `ISSUES []`: 텍스트 오프스크린/클리핑, 컨테이너 수평 오버플로, dock↔모달/콘텐츠 겹침, 금지 백엔드 용어, 영어 화면 한글 누출, 모든 가시 텍스트 WCAG AA 대비 — 발견 0건
  - 육안 최종 확인 3장(잔여 핵심 화면): `ko-dark-08-trim`(편집 모달 — dock 숨김, 구간/코덱/용량 UI 정상), `en-dark-14-413`(영어 413 큐 — 친절 문구 + Retry smaller), `ko-light-05-gallery`(라이트 갤러리 — 대비/카드/액션 정상). 결함 없음
- E2E 업로드 (`m6.log`)
  - ko/en × dark/light 각각 401 → 413 → 503 → 201: 총 **16회**, 매 시도 실제 `real_multipart` ignored cargo 테스트를 로컬 HTTP v2 검증 서버로 실행. 결과 MP4 100,676 B + JPEG 23,126 B, offsetS 1, 413 수신 시 상한 300 → 25 MB 재요청
  - M5에서 확인한 실제 Minecraft 원본 + 테스트 마커 소재, 각 MP4/JPEG·offset·원본 byte equality는 `m5-post.log`/`m5-contract.log`에 보존
- 커밋: M1 `f705ab1`, M2 `143de68`·보완 `f320e82`, M3 `2d45759`, M4 `019faa5`, M5 `be1062e`, M6 코드 `808070d` + 문서 `e9cab2b`, HEVC/AV1 실측 `6fa1db8` + 문서 `76ed810`, 서버 notice→클립→토스트 왕복 실측 `b0acff8` + 문서 `c73f3cd`, FPS 영향 실측 `5575731` + 문서 `09fcb58`, OS 보안 저장소 `19da64b` + 문서 `e8a6996`, Linux CPU 경로 오디오 `58f4275` + 문서 `18529ca`, PulseAudio 모니터 경로 `2ee2617` + 문서 `6c9e044`, PipeWire 모니터 경로 `59b97ad` + 문서 `671c82a`, 마이크 기본 소스 경로 `7cee73a` + 문서 `ef3c38b`, pactl 없는 PipeWire 경로 `a73bbf5` + 문서 `99d4017`, Wayland 세션 경계 `802f7f3` + 문서 `a64f88b`, Wayland 화면 캡처 차단·안내 UX `b0e95de` + 이 STATUS.md 문서 커밋 (base cc4548b 이후 총 35 커밋)
- git 밖 증거: `/mnt/ssd120/evidence/fullmoon-clips/m6/`(PNG 68장), `m6.log`, `m6.mjs`, `m6-initial.log`, `m6-final-cargo.log`, `m6-final-npm-test.log`, `m6-final-build.log`, `m6-final-gradle.log`, `m4-real.log`, `m4-trim.log`, `m4-full.log`, `m4-ssim.log`, `m5-post.log`, `m5-contract.log`, `m2-x11.log`, `codec-real.log`, `codec-measure.log`, `codec-cargo.log`, `codec-master.sha256`, `codec-data/`, `m3-roundtrip.log`, `m3-roundtrip-server.log`, `m3-roundtrip-client.log`, `m3-roundtrip-cargo.log`, `m3-roundtrip-cargo-full.log`, `m3-roundtrip-clip.mp4`, `m3-roundtrip-index.json`, `m3-roundtrip-thumb.jpg`, `m3-roundtrip-toast.png`, `m3-roundtrip-toast-crop.png`, `bridge-fixture/`, `fps-summary.json`, `fps-summary.txt`, `fps-method.txt`, `fps-phases.txt`, `fps-samples.log`, `fps-run.log`, `fps-cargo.log`, `fps-gradle.log`, `fps-harness/`, `keyring.log`, `keyring-cargo.log`, `keyring-proof.txt`, `keyring-harness/`, `audio-summary.txt`, `audio-clip.mp4`, `audio-run.log`, `audio-cargo.log`, `audio-cargo-ignored.log`, `audio-server-markers.log`, `audio-client-markers.log`, `audio-rcon.log`, `audio-harness/`, `pulse.log`, `pulse-run.log`, `pulse-cargo.log`, `pulse-apt.log`, `pulse-harness/`, `pw.log`, `pw-run.log`, `pw-cargo.log`, `pw-apt.log`, `pw-no-session-manager.txt`, `pw-harness/`, `mic.log`, `mic-fault.log`, `mic-summary.txt`, `mic-run.log`, `mic-cargo.log`, `mic-harness/`, `wp.log`, `wp-run.log`, `wp-summary.txt`, `wp-cargo.log`, `wp-harness/`, `wayland.log`, `wayland-run.log`, `wayland-summary.txt`, `wayland-cargo.log`, `wayland-apt.log`, `wayland-harness/`, `wayland-capture-run.log`, `wayland-capture-harness/`, `wayland-utils-apt.log`, `wayland-ux.log`, `wayland-ux.mjs`, `wayland-ux-build.log`, `wayland-ux-cargo.log`, `wayland-ux-npm-test.log`, `wayland-ux/`
- 미검증(정직): Windows/macOS UI 렌더링·패키징, 실 GPU 인코더(NVENC/AMF/QSV/VideoToolbox/VA-API) 가속, 실 GPU·Wayland 환경 게임 FPS 영향, 실제 PvP 킬·프로덕션 보스 플러그인 이벤트 매핑(로컬 Paper fixture notice→토스트 왕복은 실측 완료), Windows/macOS OS 보안 저장소, 실서비스 SNS 인증·게시·Discord 전송, Wayland 화면 캡처(포털/PipeWire screencast — 미지원, 차단 근거·안내 UX·세션 오류·오디오 경로만 실측 — `802f7f3`, `b0e95de`), 실제 Wayland 컴포지터의 실제 게임 창 캡처·FPS, 실제 마이크 하드웨어(기본 소스는 널 소스 스탠드인으로 실측 — `7cee73a`), 실제 Minecraft 클라이언트가 PipeWire로 직접 출력하는 경로(클립 오디오를 널 싱크로 재생해 모니터 캡처 — `a73bbf5`), 격전 장면 소재

## 후속 실측: HEVC/AV1 실제 인코딩 (2026-12-26 16:47~16:54 KST, commit 6fa1db8)
- 대상: `/mnt/ssd120/evidence/fullmoon-clips/codec-data/` (actually Minecraft 30초 H.264 시작 화면 클립 `clip-bbe43…`, 0.5~29.5초 = 29초 구간, SHA-256는 `codec-master.sha256`·`sha256sum -c` OK)
- 경로: `editor::tests::real_codecs`(ignored, `CLIP_ID`/`FULLMOON_DATA_ROOT`) → `clips_export` → `editor::render` → `share::run_job` 프로덕션 경로, 호스트 부하 평균 3~6에서 순차 실행
- 결과 6/6 (`codec-real.log`, 219.71초; 상세 `codec-measure.log`):
  - HEVC `libx265` fast, `-tag:v hvc1`, CRF 24, pools=2/frame-threads=1 — 1280×720 30fps, 8/25/300 MB 상한 모두 **297,588~297,628 B**, 82.1 kbps, 23.6~31.6초, SSIM All **0.994706**
  - AV1 `libaom-av1` cpu-used 7 row-mt, CRF 31 — 1280×720 30fps, 8/25/300 MB 상한 모두 **115,204~115,506 B**, 31.8~31.9 kbps, 34.8~54.6초, SSIM All **0.997496**
  - 6개 모두 `+faststart`(moov<mdat), yuv420p, 29.000초 유지, 썸네일 생성, `index.json` 등록, 원본 마스터 SHA-256 불변
- 회귀 테스트: `cargo test` **102 passed / 0 failed / 5 ignored** (`codec-cargo.log`), HEVC/AV1 인자·webview 코덱명·2-pass 오디오·해상도 티어·2스레드 상한 단위 테스트 6개 추가, `real_codecs` ignored 테스트 추가
- 한계(정직): 소재가 Minecraft 시작 화면이라 SSIM이 높게 나옴 — 격전 PvP 장면 화질과 AV1 재생 호환성은 미검증, 29초 H.264 원본의 300 MB 상한은 2-pass 없이도 1 MB 미만이라 상한 압박을 시험하지 못함(8 MB 상한은 기존 `m4-trim` 6초 144 KB로 확인)

## 후속 실측: 서버 notice → 클립 → 인게임 토스트 왕복 (2026-12-26 18:39~18:41 KST, commit b0acff8)
- 경로: 로컬 Paper 26.1.2 사본(127.0.0.1:25566, 프로덕션 서버 미변경) + 임시 `FullmoonClipBridge` fixture(`fullmoon:v1`, hello 후 클라이언트 채널 등록을 기다려 welcome, 승인된 `boss_kill:fullmoon-clips-e2e` notice 전송) → 실제 Fabric 26.1.2 dev client(`runClient`, 640×360, Xvfb :9 + xfwm4) → `highlights::tests::real_event_roundtrip`(ignored)가 실제 Minecraft PID로 X11 캡처 시작 후 notice 수신 → 3초 포스트롤 저장 → `highlights::notify(true)` → 클라이언트 `SystemToast`
- 실측 (`m3-roundtrip.log`, `m3-roundtrip-server.log`, `m3-roundtrip-client.log`, `m3-roundtrip-cargo.log`):
  - Paper: `Player824 joined the game`(18:41:21) → hello `{"type":"hello","proto":1,"client":"fullmoon","version":"3.0.0"}`(18:41:25) → `registered fullmoon:v1` → welcome → notice 3회 전송(18:41:30/34/38)
  - Client: `Sent fullmoon:v1 hello` → `Received fullmoon:v1 welcome (server proto 1, mode ACTIVE)` → `Received fullmoon:v1 notice boss_kill:fullmoon-clips-e2e`
  - Launcher: `outcome saved clip-eac1df9c19b2447aaf6eca3b9023ed7a ... [Marker { kind: "boss", offset_s: 27.081407645 }]`, test 1 passed (74.57초, 107 filtered out)
  - 저장 클립: 30.083567초 / 1280×720 H.264 / 3,609,124 B / decode OK / `+faststart`(moov 36 < mdat 9731), `index.json`에 `boss` 마커 등록, SHA-256 `4db16c351157ee252296a4c2b85ec61c97264be5a05da5d91076311d1bd678db`
  - 토스트: `m3-roundtrip-toast.png`(18:41:36 전체 프레임) 및 `m3-roundtrip-toast-crop.png` 육안 확인 — Fullmoon 토스트에 `클립을 저장했어요.` 표시
- 회귀 테스트: `cargo test` **102 passed / 0 failed / 6 ignored** (`m3-roundtrip-cargo-full.log`, exit 0), `highlights.rs`에 `listen_with`/`Outcome` 추출 및 ignored `real_event_roundtrip` 추가
- 한계(정직): notice는 프로덕션 PvP/보스 플러그인이 아니라 로컬 Paper fixture가 보낸 `fullmoon:v1` notice다. 실제 PvP 킬·프로덕션 보스 이벤트 발생원과 실서비스 서버 연동은 여전히 미검증이며, 공유 호스트 부하를 낮추기 위해 클라이언트를 640×360/5 fps로 실행했다. 이 실측은 notice→이벤트→클립 저장→토스트 왕복과 마커 정합성을 검증한다.

## 후속 실측: 실제 게임 클라이언트 캡처 중 FPS 영향 (2026-12-26 19:55~19:57 KST, commit 5575731)
- 경로: 실제 Fabric 26.1.2 dev client(640×360, 로컬 Paper 26.1.2 평지 사본 127.0.0.1:25567, Xvfb :9 + xfwm4, llvmpipe 소프트웨어 GL) + 프로덕션 Linux CPU 폴백 `recorder::started` → `obs_x264` → `xreplay`(ffmpeg x11grab 30fps → 1280×720 libx264 ultrafast 2 threads nice 12 → `/dev/shm` 1초 GOP RAM 버퍼)
- 계측: opt-in `FpsProbe`(`-Dfullmoon.perfProbe=true`)가 1초마다 `client.getFps()`·epoch_ms·Minecraft `FramerateLimitTracker` throttle 이유를 로그, ignored `recorder::tests::real_fps_impact`가 기준 30초 → 캡처 30초 → 회복 30초 A/B/A를 실행하고 `/proc/loadavg`·CPU pressure를 phase에 기록
- 결과 (`fps-summary.json`, `fps-summary.txt`, `fps-method.txt`; 102 samples, 분석 창 25개/phase, 전 구간 `throttle=NONE`):
  - 기준 **64.32 fps**(중앙값 64, 52~69) → 캡처 **64.16 fps**(중앙값 67, 직접 −0.25%) → 회복 **68.08 fps**(중앙값 69)
  - 공유 호스트 부하가 내려가는 중(load1 14.90→12.66→8.57)이라 캡처 인접 기준 평균 66.20 fps 대비로는 **−3.08%(−2.04 fps)**. 캡처 창 25표본 중 3개가 58 fps 이하(33/56/58)였고 나머지는 63~70 fps
  - 캡처 시작 순간 1~33 fps의 일시 히치가 있었고, 분석 창에서도 최대 1초 `frame_ms` 30.303 ms(기준 19.231 ms, 회복 16.393 ms)가 1회 관찰됨
  - 회귀 테스트: `cargo test` **102 passed / 0 failed / 7 ignored**, i3/mod Gradle **247 tests / 0 failures / 0 skipped**, 둘 다 exit 0 (`fps-cargo.log`, `fps-gradle.log`)
- 방법 수정(첫 시도 폐기): 첫 측정(19:33~19:35)은 Minecraft 기본 `inactivityFpsLimit=afk`가 클라이언트 시작 약 60초 후 30 fps로 제한해 캡처 전부터 기준이 오염됐다. `FramerateLimitTracker` throttle 이유를 로그에 추가하고 테스트 클라이언트에 `inactivityFpsLimit:"minimized"`를 고정해 재측정했다.
- 한계(정직): 실 GPU 인코더(NVENC/AMF/QSV/VA-API)와 실 GPU·Wayland 환경 FPS 영향, Windows/macOS, 격전 PvP 장면 FPS는 여전히 미검증이다. 이 수치는 640×360 평지·정지 화면·llvmpipe·공유 4코어 호스트의 Linux CPU 폴백 경로에서 얻은 값이며, 오디오는 ALSA/OpenAL 권한 부족으로 꺼진 상태였다.

## 후속 실측: Linux OS 보안 저장소 왕복 (2026-12-26 20:10~20:18 KST, commit 19da64b)
- 대상: `launcher/src-tauri/src/social.rs`의 OS 볼트 경로. `credential(change)`를 `credential_in(service, account, change)`로 추출해 프로덕션 상수(`dev.fullmoon.launcher.clips` / `upload`)는 그대로 두고 테스트 가능하게 만들었고, `fmc_` 토큰 형식 검증을 blocking keyring 호출 밖으로 옮겨 잘못된 토큰은 OS 서비스에 닿지 않는다
- 경로: ignored `social::tests::real_os_vault` — `FULLMOON_KEYRING_ISOLATED=1`과 격리된 `XDG_DATA_HOME`이 없으면 즉시 거부. gnome-keyring 48.0 + 비공개 D-Bus 세션 + `/dev/shm/fm-keyring-run.*` 임시 `XDG_DATA_HOME`에서 실행 (`keyring-harness/run.sh`, `keyring.log`)
- 실측: 랜덤 합성 토큰(`fmc_` + 43자, 실제 비밀값 아님)으로 None → store → read → 잘못된 토큰 거부(기존 값 유지) → replace → read → clear → None 왕복, 1 passed / 0 failed (0.56초). `keyrings/` 생성 확인, `XDG_DATA_HOME` 트리 평문 토큰 검색 0건, `login.keyring` 105 B·`user.keystore` 207 B 모두 0600
- 격리 검증: 실행 전후 실제 사용자 키링 디렉터리(`~/.local/share/keyrings`, 기존 파일 0개) 해시 `e3b0c442…b855` 동일 (`real_keyring_unchanged=yes`, `keyring-proof.txt`), 임시 `/dev/shm/fm-keyring-run.*` 정리 완료
- 회귀 테스트: `cargo test` **102 passed / 0 failed / 8 ignored** (`keyring-cargo.log`, exit 0)
- 한계(정직): Linux gnome-keyring에서만 실측했다. Windows Credential Manager·macOS Keychain 실측, 실서비스 인증/게시·Discord 실전송은 미검증이다.

## 후속 실측: Linux CPU 경로(xreplay) 오디오 (2026-12-26 22:17~22:22 KST, commit 58f4275)
- 대상: `launcher/src-tauri/src/xreplay.rs` — Linux CPU 폴백은 지금까지 비디오 전용(무음)이었다. `audio_input()`이 `pactl get-default-sink`의 `<sink>.monitor`(PulseAudio/PipeWire) → ALSA `default` 순으로 후보를 만들고, 같은 ffmpeg로 0.25초 프로브(5초 제한)에 성공한 입력만 사용한다. 실패하면 기존과 같이 비디오 전용으로 폴백한다
- 캡처 명령: 오디오가 있으면 `-f <fmt> -i <dev> -map 0:v:0 -map 1:a:0 -c:a aac -b:a 128k -ar 48000 -ac 2`를 기존 x11grab/libx264 1초 MPEG-TS 세그먼트 명령에 추가 → 같은 RAM 링(30개)과 remux 경로로 MP4에 두 스트림이 함께 저장된다. 오디오 포함 캡처가 첫 세그먼트 전에 실패하면 비디오 전용으로 1회 재시도하고, 30초 무출력 감시로 멈춘 자식을 정리한다
- 실측 경로: 실제 Fabric 26.1.2 dev client(640×360, 로컬 Paper 26.1.2 사본 127.0.0.1:25568) + 테스트 전용 `ALSA_CONFIG_PATH`(`default` playback → `plughw:Loopback,0`, capture → `plughw:Loopback,1`, `ALSOFT_DRIVERS=alsa`) + `snd-aloop` Loopback 카드. 클라이언트 로그 `OpenAL initialized on device ALSA Default`·`Sound engine started`. 호스트 부하로 Paper watchdog이 서버를 내렸던 첫 시도는 `max-tick-time=-1`로 재실행했다
- 결과(`audio-summary.txt`, `audio-clip.mp4`, `audio-run.log`, `audio-cargo.log`): `[clips] capture audio: alsa:default`, 클립 15.000초 1280×720 H.264 + AAC 48 kHz 스테레오 15.041초(차이 41 ms), 2,889,289 B. `volumedetect` mean −45.6 dB / max −28.3 dB, astats peak −28.25 dB, 채널당 721,920 샘플, −60 dB·0.4초 이상 무음 구간 없음
- 회귀 테스트: `cargo test` **104 passed / 0 failed / 9 ignored** (`audio-cargo.log`), `monitor_source_comes_from_the_default_sink`·`capture_args_add_audio_only_when_available` 추가, ignored `recorder::xreplay::tests::real_audio_capture` 1 passed(18.59초, `audio-cargo-ignored.log`)
- 한계(정직): (1) 이번 실행에서는 하네스의 RCON 패킷 길이 버그로 `/playsound` 주입이 실패해(`audio-rcon.log`) 캡처된 소리는 실제 클라이언트가 스스로 재생한 인게임 오디오(배경음)다 — 버그는 실행 후 하네스에서 수정했다. (2) 호스트에 PulseAudio/PipeWire가 없어 `pactl` 모니터 소스 경로는 미실측이고, 실측은 격리 ALSA loopback의 `alsa:default` 경로다. 실제 데스크톱의 기본 캡처 장치가 마이크일 때의 소스 선택은 미검증이다. (3) Windows/macOS 오디오와 Wayland는 여전히 미검증이다.

## 후속 실측: PulseAudio 모니터 소스 경로 (2026-12-26 23:35~23:46 KST, commit 2ee2617)
- 대상: `launcher/src-tauri/src/xreplay.rs`의 `pactl` 모니터 후보. `pactl get-default-sink` 호출에 2초 타임아웃을 추가해 응답 없는 데몬이 캡처 시작을 막지 못하게 했고(타임아웃 시 ALSA `default` 후보로 폴백), ignored `recorder::xreplay::tests::real_pulse_monitor`를 추가했다. 이 테스트는 `FULLMOON_PULSE_ISOLATED=1` 없이는 거부하고, 프로덕션 `audio_input()` 탐색을 그대로 사용한다
- 환경: 이 호스트에 PulseAudio가 없어 `pulseaudio` 17.0 + `pulseaudio-utils`를 `--no-install-recommends`로 설치(`pulse-apt.log`, `polkitd`/`rtkit` 미설치), 시스템 서비스 없이 별도 `XDG_RUNTIME_DIR`(`/dev/shm/fm-pulse-run.*`)에서 `pulseaudio -n`을 띄워 `module-null-sink sink_name=fullmoon_test`를 기본 싱크로 지정(`pulse-harness/run.sh`). 호스트 CPU pressure avg10 8.4%, load1 4.3에서 순차 실행
- 실측(`pulse.log`, `pulse-run.log`): `[pulse] discovered pulse:fullmoon_test.monitor`, 15초 ALSA 실측 클립(`audio-clip.mp4`)의 실제 Minecraft 오디오를 기본 싱크로 재생 → 모니터 소스에서 `ffmpeg -f pulse -i fullmoon_test.monitor` 1.5초 캡처: pcm_s16le 48 kHz 스테레오, mean −49.6 dB / max −36.0 dB, 143,608 샘플. ignored 테스트 1 passed(10.01초)
- 회귀 테스트: `cargo test` **104 passed / 0 failed / 10 ignored** (`pulse-cargo.log`)
- 한계(정직): (1) 실측은 격리된 PulseAudio 17.0 + 널 싱크이고, 소리는 이전 실측에서 얻은 실제 Minecraft 클립 오디오를 재생한 것이다(실제 Minecraft 클라이언트가 PulseAudio로 직접 출력하는 경로는 미실측). (2) PipeWire(pulse 호환 서버 포함)는 이 호스트에 없어 미실측이다. (3) 실제 데스크톱에서 기본 싱크의 모니터가 아닌 다른 소스가 기본일 때의 동작, Windows/macOS 오디오, Wayland는 여전히 미검증이다.

## 후속 실측: PipeWire(pulse 호환) 모니터 소스 경로 (2026-12-27 00:33~00:35 KST, commit 59b97ad)
- 대상: `launcher/src-tauri/src/xreplay.rs`의 `monitor_source()`. 세션 매니저 없이 pipewire-pulse만 띄운 실제 PipeWire 1.4.2에서 `pactl get-default-sink`가 `@DEFAULT_SINK@`(상징 토큰)를 출력하고 `set-default-sink`는 `Failure: No such entity`로 실패했다. 그대로 두면 후보가 `pulse:@DEFAULT_SINK@.monitor`라는 가짜 장치가 되므로 `@`로 시작하는 이름을 거부하도록 수정하고 단위 테스트를 추가했다(`pw-no-session-manager.txt`)
- 환경: 이 호스트에 PipeWire가 없어 `pipewire`·`pipewire-pulse` 1.4.2 + `wireplumber` 0.5.8을 `--no-install-recommends`로 설치(`pw-apt.log`), 시스템 서비스 없이 격리 `XDG_RUNTIME_DIR`/`XDG_CONFIG_HOME`/`XDG_DATA_HOME`(`/dev/shm/fm-pw-run.*`)에서 `pipewire` → `pipewire-pulse` → `wireplumber` 순으로 기동(`pw-harness/run.sh`). 호스트 CPU pressure avg10 9.4%, load1 5.3에서 순차 실행
- 실측(`pw.log`, `pw-run.log`): `pactl info` Server Name `PulseAudio (on PipeWire 1.4.2)`, `module-null-sink sink_name=fullmoon_test` 등록 후 `pactl get-default-sink=fullmoon_test`, 소스 `fullmoon_test.monitor`(float32le 2ch 48000Hz). 프로덕션 `audio_input()`이 `[pulse] discovered pulse:fullmoon_test.monitor`를 선택, `audio-clip.mp4`의 실제 Minecraft 오디오를 기본 싱크로 재생해 모니터에서 `ffmpeg -f pulse` 1.5초 캡처: pcm_s16le 48 kHz 스테레오, mean −50.8 dB / max −37.2 dB, 158,400 샘플. ignored `real_pulse_monitor` 1 passed(3.03초)
- 회귀 테스트: `cargo test` **104 passed / 0 failed / 10 ignored** (`pw-cargo.log`), `monitor_source`가 `@DEFAULT_SINK@`·`@DEFAULT_SINK@\n`을 거부하는 단언 추가
- 한계(정직): (1) WirePlumber가 하드웨어 싱크 없이 만든 `auto_null`을 기본으로 두고, 실측은 우리가 만든 널 싱크(`fullmoon_test`)와 이전 실측의 실제 Minecraft 클립 오디오 재생이다 — 실제 Minecraft 클라이언트가 PipeWire로 직접 출력하는 경로는 미실측. (2) 실제 데스크톱에서 기본 소스가 싱크 모니터가 아닌 마이크인 경우의 소스 선택, Windows/macOS 오디오, Wayland는 여전히 미검증이다.

## 후속 실측: 마이크가 기본 소스인 데스크톱 (2026-12-27 00:53~00:55 KST, commit 7cee73a)
- 대상: `launcher/src-tauri/src/xreplay.rs`의 `audio_input()`. PulseAudio/PipeWire가 응답하면 게임 오디오는 기본 싱크 모니터뿐인데, 기존 후보 목록은 모니터 프로브가 실패하면 ALSA `default`로 폴백했다. PulseAudio 데스크톱에서 ALSA `default`는 `libasound2-plugins`를 통해 기본 소스(보통 마이크)로 연결되므로 마이크가 조용히 녹음될 수 있었다. 이제 Pulse 호환 서버가 응답하면 모니터가 열리지 않을 때 비디오 전용으로 남고, 서버가 아예 없을 때(pactl 없음/실패)만 ALSA `default`를 쓴다
- 환경: PulseAudio 17.0(격리 `XDG_RUNTIME_DIR`)에 `module-null-sink sink_name=fullmoon_test`(기본 싱크)와 `module-null-source source_name=fullmoon_mic`(마이크 스탠드인, 기본 소스)를 만들고, 클라이언트용 `ALSA_CONFIG_PATH`에 `pcm.!default { type pulse }`를 지정해 PulseAudio 데스크톱의 `~/.asoundrc`와 같은 상태를 만들었다(`mic-harness/run.sh`, 호스트 load1 6.0, cpu pressure avg10 8.0%)
- 정상 실측(`mic.log`, `mic-summary.txt`): `default_source=fullmoon_mic`인데도 프로덕션 `audio_input()`이 `[mic] default source=fullmoon_mic discovered pulse:fullmoon_test.monitor`를 선택. 실제 Minecraft 클립 오디오를 기본 싱크로 재생해 모니터에서 캡처: mean −52.5 dB / max −36 dB. 같은 순간 ALSA `default`(→pulse 기본 소스) 캡처는 max −91 dB(디지털 무음)로, 폴백이 마이크(무음 스탠드인)를 잡았음을 확인. ignored 테스트 1 passed(5.39초)
- 폴트 주입(`mic-fault.log`): `pactl`을 PATH 앞에 스텁으로 두어 존재하지 않는 싱크 이름을 출력하게 하면(모니터 프로브 실패) `audio_input()`이 `None`을 반환해 비디오 전용으로 남음. ignored 테스트 1 passed(0.09초)
- 회귀 테스트: `cargo test` **104 passed / 0 failed / 11 ignored** (`mic-cargo.log`), ignored `real_pulse_mic_default_source` 추가
- 한계(정직): 마이크는 실제 하드웨어가 아니라 널 소스(무음) 스탠드인이며, 실측이 확인한 것은 (1) 기본 소스가 마이크여도 싱크 모니터를 고른다 (2) 폴백하지 않는다 두 가지다. 실제 마이크 장치의 신호, 실제 Minecraft 클라이언트가 PulseAudio로 직접 출력하는 경로, Windows/macOS·Wayland는 여전히 미검증이다.

## 후속 실측: pactl 없는 순수 PipeWire(WirePlumber) 모니터 경로 (2026-12-27 01:15~01:34 KST, commit a73bbf5)
- 대상: `launcher/src-tauri/src/xreplay.rs`의 오디오 입력 탐색. `pactl`은 `pulseaudio-utils` 소유인데 `pipewire-pulse`는 이를 Suggest만 하므로, pactl 없는 순수 PipeWire 데스크톱에서는 `pactl get-default-sink` 스폰이 실패하고 기존 코드가 "Pulse 서버 없음"으로 오판해 ALSA `default`(데스크톱에서 기본 소스=마이크로 연결될 수 있음)로 폴백하는 결함이 있었다. 이제 `pulse_monitor()`가 `pactl get-default-sink`(2초 타임아웃) → 실패/부재 시 `pw-dump`(2초 타임아웃) 순으로 조회하고, `wireplumber_default_sink()`가 `PipeWire:Interface:Metadata`의 `props.metadata.name=="default"`에서 `default.audio.sink` 값을 JSON 객체(`{"name":...}`) 또는 JSON 문자열 두 형태 모두 파싱한다. 둘 중 하나라도 서버가 응답하면 모니터를 못 열 때 비디오 전용으로 남고, `pactl`도 `pw-dump`도 서버에 닿지 못할 때만 ALSA `default`를 쓴다
- 환경: 이전 턴에 `--no-install-recommends`로 설치된 `pipewire`·`pipewire-pulse` 1.4.2 + `wireplumber` 0.5.8을 시스템 서비스 없이 격리 `XDG_RUNTIME_DIR`/`XDG_CONFIG_HOME`/`XDG_DATA_HOME`(`/dev/shm/fm-wp-run.*`)에서 `pipewire` → `pipewire-pulse` → `wireplumber` 순으로 기동(`wp-harness/run.sh`). 호스트 load1 6.28, cpu pressure avg10 8.99%, io avg10 2.86%에서 순차 실행(직전 대형 빌드·타 레인 부하 하강 확인 후)
- 실측(`wp.log`, `wp-run.log`, `wp-summary.txt`): 하네스가 `pactl`(정상 PATH, 설정 전용)로 `module-null-sink sink_name=fullmoon_test`를 기본 싱크로 지정한 뒤, `pw-dump`에서 `default.audio.sink = {"name": "fullmoon_test"}` 확인. 제품 테스트는 PATH에 `ffmpeg`와 `pw-dump` 심링크만 둔 상태(`pactl` 부재를 하네스·테스트 양쪽에서 단언)에서 프로덕션 `audio_input()`을 실행해 `[wp] discovered pulse:fullmoon_test.monitor without pactl` 기록, `audio-clip.mp4`의 실제 Minecraft 오디오를 기본 싱크로 재생해 모니터에서 `ffmpeg -f pulse` 1.5초 캡처 mean −50.8 dB / max −37.2 dB. ignored `real_wireplumber_without_pactl` 1 passed(3.07초)
- 회귀 테스트: `cargo test` **105 passed / 0 failed / 12 ignored** (`wp-cargo.log`), `wireplumber_default_sink_reads_the_default_audio_sink` 단위 테스트(객체·문자열 형태, 다른 메타데이터 저장소 무시, 비JSON·빈 배열)와 ignored `real_wireplumber_without_pactl` 추가
- 한계(정직): (1) 실측은 격리 파이프라인의 널 싱크와 이전 실측의 실제 Minecraft 클립 오디오 재생이며, 실제 Minecraft 클라이언트가 PipeWire로 직접 출력하는 경로는 여전히 미검증이다. (2) 이 환경은 `pactl`이 설치돼 있어 하네스 설정에만 쓰고 제품 경로에서는 PATH에서 제외했다 — 완전히 pactl 없는 데스크톱의 패키지 구성 자체는 모사한 것이다. (3) 실제 하드웨어 기본 싱크·실제 마이크 장치, Wayland, Windows/macOS 오디오는 여전히 미검증이다.

## 후속 실측: Wayland 세션 경계 (2026-12-27 02:11~02:15 KST, commit 802f7f3)
- 대상: `launcher/src-tauri/src/xreplay.rs`의 `record()`. Linux 화면 캡처는 `x11grab`/XComposite라서 Wayland 전용 세션(`WAYLAND_DISPLAY` 있고 `DISPLAY` 없음)에서는 동작할 수 없는데, 기존 코드는 X11 창 탐색 루프를 먼저 돌아 `x11rb::connect` 실패 → `window(pid)=None` → 1초 간격 무한 대기했고 뒤의 `"X11 required"` 검사에는 도달하지 못했다. `require_display(display, wayland_display)`를 창 탐색 앞으로 옮겨 Wayland 전용 세션이면 즉시 `Wayland screen capture is not supported; X11 (XWayland) display required`, 표시가 전혀 없으면 `X11 required`로 실패하고, X11 세션은 기존과 동일하게 진행한다
- 환경: `weston` 14.0.2를 `--no-install-recommends`로 설치(`wayland-apt.log`)하고 시스템 서비스 없이 격리 `XDG_RUNTIME_DIR`/`XDG_CONFIG_HOME`/`XDG_DATA_HOME`(`/dev/shm/fm-wl-run.*`)에서 `weston --backend=headless-backend.so --socket=wayland-test` → `pipewire` → `pipewire-pulse` → `wireplumber` 순으로 기동(`wayland-harness/run.sh`). 하네스(정상 PATH, 설정 전용)가 `module-null-sink sink_name=fullmoon_test`를 기본 싱크로, `module-null-sink sink_name=fullmoon_mic_standin`의 무음 모니터를 기본 소스(마이크 스탠드인)로 지정(`pipewire-pulse`는 `module-null-source`를 거부). 제품 테스트는 PATH에 `ffmpeg`·`pw-dump` 심링크만 둔(pactl 부재) 상태로 `XDG_SESSION_TYPE=wayland`, `WAYLAND_DISPLAY=wayland-test`, `DISPLAY` 없음 환경에서 실행. 호스트 load1 5.53, cpu pressure avg10 9.24%, io avg10 2.31%에서 순차 실행
- 실측(`wayland.log`, `wayland-run.log`, `wayland-summary.txt`): `pw-dump` 메타데이터 `default.audio.sink = {"name": "fullmoon_test"}`, `default.audio.source = {"name": "fullmoon_mic_standin"}`. `record(pid)`가 즉시 `Wayland screen capture is not supported; X11 (XWayland) display required`로 거부(무한 대기 없음). 프로덕션 `audio_input()`이 `pulse:fullmoon_test.monitor`를 발견, `audio-clip.mp4`의 실제 Minecraft 오디오를 기본 싱크로 재생해 모니터 캡처 mean −50.8 dB / max −37.2 dB(비무음), 같은 순간 Pulse 기본 소스(마이크 스탠드인) 캡처는 mean −91 dB / max −91 dB(디지털 무음)로 폴백 없음을 확인. ignored `real_wayland_session_pipewire_monitor` 1 passed(4.27초)
- 회귀 테스트: `cargo test` **106 passed / 0 failed / 13 ignored** (`wayland-cargo.log`). `wayland_only_session_reports_x11_required` 단위 테스트(X11 존재·공백·Wayland 전용·표시 없음)와 ignored `real_wayland_session_pipewire_monitor` 추가
- 한계(정직): (1) Wayland 화면 캡처(포털/PipeWire screencast)는 구현하지 않았고 여전히 미지원이다 — 이번 경계는 Wayland 전용 세션의 실패 경로와 오디오 소스 선택을 고정한 것이다. (2) 실측은 Weston headless 컴포지터 + 널 싱크/무음 스탠드인 + 이전 실측의 실제 Minecraft 클립 오디오 재생이며, 실제 Wayland 데스크톱의 게임 창·실제 마이크 하드웨어·실제 Minecraft 클라이언트가 PipeWire로 직접 출력하는 경로는 미검증이다. (3) 하네스 설정에는 `pactl`을 썼고 제품 경로 PATH에서는 제외했다. Windows/macOS 오디오는 여전히 미검증이다.

## 후속 실측: Wayland 화면 캡처 차단 근거와 사용자 안내 UX (2026-12-27 02:30~02:46 KST, commit b0e95de)
- 결론: Wayland 화면 캡처(포털 ScreenCast/PipeWire screencast)는 이번 슬라이스에서 구현하지 않고 미지원으로 남긴다. 대신 (1) 차단 근거를 이 호스트에서 실측하고 (2) Wayland 전용 세션에서 "네트워크와 화면 녹화 권한을 확인해 주세요"라는 잘못된 재시도 문구가 뜨던 상태를 정확한 안내로 바꾸고 캡처 토글을 비활성화했다
- 차단 근거 실측(`wayland-capture-run.log`, `wayland-capture-harness/run.sh`): (a) `xdg-desktop-portal` 패키지·바이너리 없음, 세션 D-Bus에 ScreenCast 포털 없음(`org.freedesktop.impl.portal.Secret`만 존재) (b) 격리 Weston 14.0.2 headless의 `wayland-info` 글로벌 19개에 `weston_capture_v1`는 있으나 `zwlr_screencopy_manager_v1`(wlroots screencopy, `xdg-desktop-portal-wlr`가 요구) 없음 (c) 설치된 ffmpeg 입력 장치에 PipeWire 비디오 입력 없음(화면 입력은 `x11grab`, `kmsgrab`뿐) — 포털이 넘겨주는 PipeWire 비디오 노드를 기존 ffmpeg 파이프라인이 직접 소비할 수 없어 별도 PipeWire/GStreamer 캡처 백엔드가 필요 (d) 포털 ScreenCast는 사용자 동의 선택기(모니터/창 선택)를 거치는 대화형 흐름이라 PID로 JVM 창을 지정하는 현재 `x11grab -window_id` 모델과 맞지 않는다
- 구현(`b0e95de`): `xreplay::wayland_only_display()`/`wayland_only()`를 `require_display()`와 공유(단위 테스트), `recorder::reason()`(1=Wayland 전용) 추가, `clips::status_message(state, reason, playing)`가 state 3+reason 1을 `"wayland"`로 매핑(단위 테스트), `clips.wayland` 문구를 ko/en에 추가하고 Clips 화면이 이를 표시하며 캡처 토글을 비활성화, clips 계약 테스트가 문구·배선을 검증
- UI 실측(`wayland-ux.log`, `wayland-ux/report.json`, `wayland-ux/wayland-ko-dark.png`, `wayland-ux/wayland-en-light.png`): headless Chromium 1280×820에서 `clips_status.message="wayland"` 목 상태로 ko-dark·en-light 렌더 — 상태 문구가 각각 `Wayland 전용 세션이에요. 화면 캡처에는 X11 디스플레이가 필요하니 XWayland나 X11 세션에서 게임을 실행해 주세요.` / `This is a Wayland-only session. Screen capture needs an X11 display, so start the game with XWayland or from an X11 session.`로 표시되고 "캡처 시작"/"Resume capture" 버튼 disabled=true, 페이지 오류 0건. ko-dark 스크린샷 육안 확인(문구 잘림·겹침 없음)
- 회귀 테스트: `cargo test` **107 passed / 0 failed / 13 ignored** (`wayland-ux-cargo.log`), `npm test` **57 passed / 0 failed** (`wayland-ux-npm-test.log`), `npm run build` 성공(`wayland-ux-build.log`). 격리 Weston+PipeWire에서 ignored `real_wayland_session_pipewire_monitor` 재실행 1 passed(4.19초, 모니터 mean −50.7 dB / max −37.2 dB, 마이크 스탠드인 −91 dB, `wayland_only()` 참 단언 포함 — `wayland-capture-run.log`)
- 한계(정직): Wayland 화면 캡처는 여전히 미지원이고 실제 Wayland 데스크톱의 게임 창 캡처·FPS는 미검증이다. UI 실측은 목 `clips_status` 응답으로 문구·버튼 상태를 렌더한 것이며, Rust 쪽 reason 배선은 `status_message`·`wayland_only_display` 단위 테스트와 `wayland_only()` 환경 단언으로 확인했다. `wayland-info` 확인용으로 `wayland-utils`를 `--no-install-recommends`로 추가 설치했다(`wayland-utils-apt.log`).
