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
  - [x] Linux CPU 경로 출력 오디오 — PulseAudio/PipeWire 기본 출력 monitor `.monitor` → AAC 128k/48 kHz, 서버/FFmpeg 미지원 시 `-an` 폴백; Xvfb+격리 PulseAudio 실제 8초 클립 재생으로 PCM RMS 1847.3·440 Hz 검증 (`linux-audio/run3/analysis.json`)
  - [x] Wayland 지원 (sway/wlroots wlr-screencopy) — 실제 Wayland 클라이언트를 프로덕션 경로로 6초 녹화: 961,285 B/6.000 s/H.264 1280×720 30/1 180프레임/6 segments, 이벤트 프레임 640×360 RGB24 6/6·평균 RGB 89.84; sway IPC·wl_output v4 name으로 PID 출력 선택, 창 매핑 전 첫 출력 오선택 방지·DISPLAY 혼합 세션 8초 지연 제거(ready 1594/1603 ms, 디코딩 RGB 190,32,31), X11 창 우선 후 Wayland 폴백, 백엔드 없음 시 무한 대기 제거; 이벤트 감지기 지연 창 대기 순수 1632ms·혼합 1637ms·HEADLESS-1(1024×576, BGR 32,32,192) (`wayland-ready/run-1798358537/`, `wayland-event-ready/run-1798360392/`)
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
- M2 보완 f320e82 · m2-x11.log: 실제 Minecraft 26.1.2 시작 화면, X11 창 PID 지정 → RAM → 무재인코딩 MP4 → 썸네일. 7.000초/1,386,113 B, clip-94d474…jpg 육안 확인. 당시 Linux CPU 경로는 무음이었고 후속 Linux 오디오 경계에서 해소됐다. Wayland 미지원.
- M2 후속 Linux CPU 오디오 · `xreplay` 기본 출력 monitor AAC; Xvfb+격리 PulseAudio에서 실제 H.264/AAC 8초 클립 재생 → 744,102 B/6.0225 s/1124×720 H.264 180프레임/AAC 48 kHz 2ch/RMS 1847.3(−24.98 dBFS)/440 Hz/AV 길이차 0.0225 s, 유휴 세그먼트 2·최종 6, `cargo test` 124 passed/0 failed/12 ignored·`custom-protocol` 빌드 22.07 s (`linux-audio/run3/analysis.json`, `linux-audio/cargo-test.log`)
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
- 커밋: M1 `f705ab1`, M2 `143de68`·보완 `f320e82`, M3 `2d45759`, M4 `019faa5`, M5 `be1062e`, M6 코드 `808070d` + 문서 `e9cab2b`, HEVC/AV1 실측 `6fa1db8` + 문서 `76ed810`, 서버 notice→클립→토스트 왕복 실측 `b0acff8` + 문서 `c73f3cd`, FPS 영향 실측 `5575731` + 문서 `09fcb58`, OS 보안 저장소 `19da64b` + 이 STATUS.md 문서 커밋 (base cc4548b 이후 총 21 커밋)
- git 밖 증거: `/mnt/ssd120/evidence/fullmoon-clips/m6/`(PNG 68장), `m6.log`, `m6.mjs`, `m6-initial.log`, `m6-final-cargo.log`, `m6-final-npm-test.log`, `m6-final-build.log`, `m6-final-gradle.log`, `m4-real.log`, `m4-trim.log`, `m4-full.log`, `m4-ssim.log`, `m5-post.log`, `m5-contract.log`, `m2-x11.log`, `codec-real.log`, `codec-measure.log`, `codec-cargo.log`, `codec-master.sha256`, `codec-data/`, `m3-roundtrip.log`, `m3-roundtrip-server.log`, `m3-roundtrip-client.log`, `m3-roundtrip-cargo.log`, `m3-roundtrip-cargo-full.log`, `m3-roundtrip-clip.mp4`, `m3-roundtrip-index.json`, `m3-roundtrip-thumb.jpg`, `m3-roundtrip-toast.png`, `m3-roundtrip-toast-crop.png`, `bridge-fixture/`, `fps-summary.json`, `fps-summary.txt`, `fps-method.txt`, `fps-phases.txt`, `fps-samples.log`, `fps-run.log`, `fps-cargo.log`, `fps-gradle.log`, `fps-harness/`, `keyring.log`, `keyring-cargo.log`, `keyring-proof.txt`, `keyring-harness/`; PUBG Linux CPU 오디오 증거는 `/mnt/ssd120/evidence/fullmoon-pubg/linux-audio/{run3/{analysis.json,test.log,audio-capture.mp4},run2/{test.log,analysis.json},cargo-test.log,cargo-build.log}`; PUBG Wayland 증거는 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-probe/{run-1798352317/{capture-test.log,event-test.log,ffprobe.json,wayland-capture.mp4},cargo-test.log,cargo-build.log,start_sway_only.sh,run_wayland_measure.sh}`
- 미검증(정직): Windows/macOS UI 렌더링·패키징, 실 GPU 인코더(NVENC/AMF/QSV/VideoToolbox/VA-API) 가속, 실 GPU·Wayland 환경 게임 FPS 영향, GNOME/KDE xdg-desktop-portal Wayland·실 PUBG Wayland 경기, 실제 PvP 킬·프로덕션 보스 플러그인 이벤트 매핑(로컬 Paper fixture notice→토스트 왕복은 실측 완료), Windows/macOS OS 보안 저장소, 실서비스 SNS 인증·게시·Discord 전송, 실제 PUBG 라이브 게임 출력 오디오, 격전 장면 소재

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

## 후속 실측: Wayland wlr-screencopy 캡처 (2026-12-27 15:10~15:18 KST)
- 대상: Linux CPU 경로 `xreplay::record`/`save`와 PUBG 이벤트 감지 `pubg_events::capture_args`의 Wayland 백엔드. 이전 구현은 X11 `_NET_WM_PID`/`x11grab`만 지원해 순수 Wayland에서 창을 찾지 못하면 대기하거나 Linux에서도 `gdigrab`을 시도했다.
- 수정: `launcher/src-tauri/src/wayland_capture.rs`가 `zwlr_screencopy_manager_v1`로 `wl_shm` XRGB8888/ARGB8888을 캡처해 FFmpeg rawvideo(`bgr0`/`bgra`)로 공급한다. Wayland 소켓 대기는 `poll` 3초 타임아웃과 row-padding 제거를 포함한다. `xreplay`는 X11 창을 8초 우선 탐색한 뒤 없으면 Wayland 출력 캡처로 전환하고, 백엔드가 없으면 오류로 반환한다. PUBG 이벤트 감지는 Wayland에서 3Hz rawvideo를 640×360 RGB24로 받아 기존 `Vision` 분석 루프를 재사용한다. Linux의 `gdigrab` 폴백은 제거했다.
- 실측(sway 1.10.1 headless + `WLR_RENDERER=pixman`, `weston-simple-shm` 실제 Wayland 클라이언트, 프로덕션 ignored 테스트): `wayland-capture.mp4` `5,112,549 B`/`6.000 s`/H.264 `1280×720` `30/1` `180 frames`/`6 segments`, 4fps 디코딩 샘플 `24 frames` 평균 luma `135.61`·최대 프레임 차이 `32.41`; 이벤트 프레임 `6/6`(각 `691,200 B`, 평균 RGB `136.57`, 최대 프레임 차이 `54.50`). 이미지 직접 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **129 passed / 0 failed / 14 ignored** (5.27 s), `cargo build --features custom-protocol` 성공(15.03 s). 프론트엔드 변경은 없어 기존 `npm test` 58/58·`npm run build` 결과를 유지한다.
- 한계(정직): sway/wlroots의 `zwlr_screencopy_manager_v1` 경로만 구현·실측했다. 이 호스트의 `xdg-desktop-portal-wlr` ScreenCast는 DRM render node 권한/DMA-BUF 부재로 `Start` response=2로 거부됐으며, GNOME/KDE 포털 Wayland·XWayland 혼합 세션·실 GPU·실 PUBG Wayland 경기·Wayland 게임 FPS 영향은 미검증이다. Wayland 캡처는 창 단위가 아니라 출력 전체를 읽는다(출력 선택은 다음 절에서 보완).

## 후속 실측: Wayland 게임 창 출력 선택 (2026-12-27 16:20~16:43 KST)
- 대상: `xreplay::record`와 `pubg_events::run`의 Wayland 캡처가 첫 번째 출력만 읽던 한계. 게임 창이 두 번째 출력에 있으면 배경만 녹화됐다.
- 수정: `WaylandCapture::connect_for_pid(pid)`가 sway IPC `get_tree`로 PID의 현재 workspace 출력을 찾고, `wl_output` v4 `name`과 매칭되는 출력을 `capture_output` 대상으로 선택한다. `xreplay`·`pubg_events`의 프로덕션 경로와 ignored 테스트가 이 경로를 사용하며, sway IPC/출력명이 없으면 첫 출력으로 폴백한다.
- 실측(sway 1.10.1 headless 2출력: 기본 `HEADLESS-2` 800×600 파랑, 대상 `HEADLESS-1` 1024×576 빨강; `weston-simple-shm`를 대상으로 이동): 선택 원시 프레임 `1024×576` BGR `32,32,192`, 녹화 MP4 `946,365 B`/`6.000 s`/H.264 `1280×720` `30/1` `180 frames`/`6 segments`, 디코딩 배경 `RGB 190,32,31`, 4fps 샘플 `24 frames` 평균 luma `84.82`·최대 프레임 차이 `1.50`; 이벤트 프레임 `6/6`(각 `691,200 B`, 평균 RGB `89.84`, 최대 프레임 차이 `2.21`). 이미지 직접 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **131 passed / 0 failed / 14 ignored** (5.54 s), `cargo build --features custom-protocol` 성공(28.71 s). 프론트엔드 변경은 없어 기존 `npm test` 58/58·`npm run build` 결과를 유지한다.
- 한계(정직): sway IPC 기반 출력 선택은 sway/wlroots에서만 검증했다. sway 외 compositor·PID/출력명 부재 시 첫 출력으로 폴백하며, GNOME/KDE 포털 Wayland·XWayland 혼합 세션·실 GPU·실 PUBG Wayland 경기·Wayland 게임 FPS 영향은 미검증이다.

## 후속 실측: Wayland 창 준비 대기·혼합 세션 백엔드 선택 (2026-12-27 17:00~17:06 KST)
- 대상: 게임 프로세스가 먼저 감지돼 Wayland 창이 아직 매핑되지 않았을 때 `select_backend`가 첫 출력을 즉시 잡아 다른 출력을 녹화하던 경계, 그리고 `DISPLAY`가 있는 세션에서 네이티브 Wayland 창도 X11 8초를 기다리던 경계.
- 수정: `wayland_capture`가 sway IPC 트리에서 PID view의 `shell`을 구분(`xwayland` 여부)하고, `xreplay::select_backend`가 네이티브 Wayland view가 나타날 때까지 최대 8초 기다린 뒤 해당 출력으로 캡처를 시작한다. XWayland view는 X11 창을 우선하고, sway 외 compositor나 view가 끝까지 없을 때는 기존 첫 출력 폴백을 유지한다.
- 실측(sway 1.10.1 2출력, `sleep 1.5; exec weston-simple-shm`로 창 매핑 지연, 빨강 `HEADLESS-1` 대상): 순수 Wayland `ready_ms=1594`, MP4 `961,285 B`/`6.000 s`/H.264 `1280×720` `180 frames`/`6 segments`, 디코딩 배경 `RGB 190,32,31`; `DISPLAY=:99`(Xvfb 빈 X11 서버) 혼합 `ready_ms=1603`, `961,925 B`/`6.000 s`, 같은 red 배경. 두 회차 모두 `Wayland capture output: HEADLESS-1`. 이미지 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **132 passed / 0 failed / 15 ignored** (5.23 s), `cargo build --features custom-protocol` 성공(14.34 s). 프론트엔드 변경은 없어 기존 `npm test` 58/58·`npm run build` 결과를 유지한다.
- 한계(정직): 이 호스트에 Xwayland 바이너리가 없어 실제 XWayland 창은 미검증이며, `DISPLAY+WAYLAND_DISPLAY` 혼합 환경에서 지연 제거를 실측했다. sway 외 compositor의 첫 출력 폴백과 실제 PUBG Wayland 경기·게임 FPS는 여전히 미검증이다.

## 후속 실측: Wayland 이벤트 감지기 창 준비 대기 (2026-12-27 17:16~17:36 KST)
- 대상: `pubg_events::run`이 `recorder::state() == 2`가 되자마자 `WaylandCapture::connect_for_pid`를 호출해, 게임 창이 아직 매핑되지 않았으면 다중 출력에서 첫 출력을 이벤트 감지 대상으로 굳히던 경계. 녹화 경로(`xreplay::select_backend`)의 준비 대기가 이벤트 감지에는 적용되지 않았다.
- 수정: `SwayView::capture_ready`로 네이티브 Wayland view 매핑·XWayland/혼합 세션·sway 외 폴백 조건을 공유하고, `pubg_events::select_linux_target`이 최대 8초 동안 view를 기다린 뒤 올바른 출력으로 이벤트 프레임을 시작한다. XWayland는 X11 창을 우선하고, 기존 첫 출력 폴백은 유지한다.
- 실측(sway 1.10.1 headless 2출력: 첫 출력 `HEADLESS-2` 800×600, 대상 `HEADLESS-1` 1024×576 빨강; `sleep 1.5; exec weston-simple-shm`로 매핑 지연, 프로덕션 ignored `real_wayland_delayed_event_target`): 순수 Wayland `ready_ms=1632`, `DISPLAY=:99` Xvfb 혼합 `ready_ms=1637`; 두 회차 모두 `HEADLESS-1`(1024×576)·코너 BGR `32,32,192`·테스트 `1 passed/0 failed`(1.63/1.64 s). 이미지 직접 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **133 passed / 0 failed / 16 ignored** (5.31 s), `cargo build --features custom-protocol` 성공(15.21 s). 프론트엔드 변경은 없어 기존 `npm test` 58/58·`npm run build` 결과를 유지한다. 첫 전체 `cargo test`에서 기존 `pubg_replay` mtime 동률 간헐 실패 1회 후 재실행 통과(해당 코드 미수정, 3.11에서 결정적 tie-breaker로 해결).

## 후속 실측: PUBG 리플레이 최신 선택 결정성 (2026-12-27 17:42~17:50 KST)
- 대상: `pubg_replay::latest_in`이 mtime만으로 정렬해 같은 mtime의 `.replay`/`.json` sidecar에서 `read_dir` 순서에 따라 선택이 달라지던 경계. `key_value_and_sidecar_files_are_supported`가 파일시스템 mtime 해상도에 따라 간헐 실패했다.
- 수정: `sort_candidates`에 `mtime desc` 뒤 `path asc` 결정적 2차 tie-breaker를 추가하고, 테스트는 `File::set_modified`로 명시적 mtime을 설정하며 동일 mtime에서 입력 순서를 뒤집어도 JSON sidecar가 결정적으로 선택되는 회귀 테스트를 추가했다.
- 실측: `pubg_replay::tests` 10회 연속 모두 `6 passed / 0 failed`, 전체 `cargo test` **134 passed / 0 failed / 16 ignored**(5.28 s), `cargo build --features custom-protocol` 성공(19.57 s), Node 22 `npm test` 58/58. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/pubg-replay-tiebreak/`.

## 후속 실측: XWayland `_NET_WM_PID` 없는 창 제목 기반 연결 (2026-12-27 17:46~18:06 KST)
- 대상: sway가 XWayland view(`shell=xwayland`)로 식별한 창이 `_NET_WM_PID`를 게시하지 않으면 PID 기반 X11 탐색이 실패해 녹화·이벤트 감지가 8초 대기 후 Wayland 출력 전체로 폴백하던 경계.
- 수정: `wayland_capture::sway_view_in_tree`가 view 제목을 반환하고, XWayland view에서 `_NET_CLIENT_LIST`에 같은 제목의 X11 창이 유일할 때만 `xreplay::select_backend`와 `pubg_events::select_linux_target`이 그 창을 선택한다. 제목 없음/중복은 기존 PID·Wayland 폴백 유지.
- 실측(Debian `xwayland` 24.1.6 + `libxcvt0`를 레포 밖 추출·`WLR_XWAYLAND` 지정, sway 1.10.1 headless, `xmessage` 제목 `PUBG XWayland`, `_NET_WM_PID` 부재 확인): 녹화 `ready_ms=549`·`window=0x400020`·MP4 `201,551 B`/`6.000 s`/H.264 `1280×560`·`180 frames`·24프레임 평균 luma `245.50`·`6 segments`; 이벤트 `ready_ms=550`·`window_id=0x400020`; 두 ignored 테스트 각 `1 passed/0 failed`. 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **134 passed / 0 failed / 18 ignored**(5.31 s), `cargo build --features custom-protocol` 성공(15.37 s), Node 22 `npm test` 58/58. 전 단계 pressure io avg10 최대 `15.54`·활성 대형 빌드 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-mixed/`.

## 후속 실측: XWayland 중복 제목 창 WM_CLASS 판별 (2026-12-27 18:16~18:32 KST)
- 대상: 3.12의 제목 기반 XWayland 창 연결은 같은 제목의 X11 창이 둘 이상이면 후보를 포기해 8초 뒤 Wayland 출력 전체 캡처로 폴백하던 경계.
- 수정: `wayland_capture::sway_view_in_tree`가 XWayland view의 `window_properties.class/instance`를 반환하고, `xreplay::window_by_match`가 제목 일치 후보를 `(instance+class) → instance → class → 제목 단독` 순으로 좁혀 유일할 때만 창을 선택한다. 녹화·이벤트 감지가 같은 판별을 공유하며, 유일 후보가 없으면 기존 Wayland 폴백을 유지한다.
- 실측(Xwayland 24.1.6 + sway 1.10.1 headless, 제목 `PUBG Duplicate` 공유·`-name`이 다른 `xmessage` 2개, `_NET_WM_PID` 없음·제목 중복 2건 확인): 녹화 `ready_ms=553`·`window=0x600020`·`class=fullmoon-target`·MP4 `201,809 B`/`6.000 s`/H.264 `1280×560`·`180 frames`·24프레임 평균 luma `245.44`·`6 segments`; 이벤트 `ready_ms=551`·`window_id=0x600020`·`class=fullmoon-target`; 두 ignored 테스트 각 `1 passed/0 failed`. 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 20 ignored**(5.23 s), `cargo build --features custom-protocol` 성공(17.29 s), Node 22 `npm test` 58/58. 전 단계 pressure io avg10 최대 `12.57`·활성 대형 빌드 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-dup-title/`.

## 후속 실측: Wayland 출력 모드 변경 중 녹화·이벤트 감지 연속성 (2026-12-27 18:31~18:47 KST)
- 대상: 출력 모드가 바뀌면 `record_wayland`가 `frame.info` 불일치로 종료해 세션 재시작·RAM 버퍼 소실(2초 지연)이 발생하고, `pubg_events::run_wayland_target`도 최초 크기와 다르면 종료돼 이벤트 감지가 재시작 없이 멈추던 경계.
- 수정: `record_wayland`는 같은 `WaylandCapture`와 RAM GOP 버퍼를 유지한 채 ffmpeg 인코더만 새 크기로 재기동하고 구간 수집을 이어간다. `run_wayland_target`은 매 재연결 시 새 `FrameInfo`로 캡처 인자를 다시 만든다.
- 실측(sway 1.10.1 headless `HEADLESS-1`, `weston-simple-shm`, `swaymsg -- output HEADLESS-1 mode --custom 800x600`로 1024×576→800×600 변경): 녹화 `3→6 segments`·캡처 태스크 생존·MP4 `834,275 B`/`5.300 s`/H.264 `1280×720`·`159 frames`·21프레임 평균 luma `85.09`; 이벤트 `alive_after_resize=true`; 두 ignored 테스트 각 `1 passed/0 failed`(7.04 s / 4.59 s). 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 22 ignored**(5.21 s), `cargo build --features custom-protocol` 성공(16.63 s), Node 22 `npm test` 58/58. 전 단계 pressure io avg10 최대 `5.60`·활성 대형 빌드 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-resize/`.

## 후속 실측: X11 창 크기 변경 중 녹화·이벤트 감지 연속성 (2026-12-27 19:16~19:37 KST)
- 대상: ffmpeg x11grab `-window_id`가 시작 시 창 크기를 고정해, 창을 키우면 조용히 잘린 영역만 녹화·분석하고 줄이면 X_GetImage 오류로 ffmpeg가 종료돼 RAM 버퍼가 날아가던 경계.
- 수정: `xreplay::window_size`/`wait_window_size_change`로 250ms 간격 창 크기 변화를 감지해 `record_x11`은 같은 RAM GOP 버퍼를 유지한 채 인코더만 새 크기로 재기동하고, `pubg_events::run_screen_target`은 리사이즈 감지 시 프레임 리더를 재기동한다(축소 자동 종료도 새 크기로 복구).
- 실측(XWayland 24.1.6 + sway 1.10.1 headless, `xmessage` 제목 `PUBG Resize`, 396×173→596×273): 녹화 `3→6 segments`·생존·MP4 `193,894 B`/`6.000 s`/H.264 `1280×560`·`180 frames`·프레임 크기 `1280×560` 90 + `1280×586` 90·평균 luma `247.22`; 이벤트 `restarts=1`·`alive_grow=true`·`alive_shrink=true`; 두 ignored 테스트 각 `1 passed/0 failed`(10.31 s / 9.17 s). 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 24 ignored**(5.24 s), `cargo build --features custom-protocol` 성공(19.76 s), Node 22 `npm test` 58/58. 전 단계 pressure io avg10 최대 `18.80`·활성 대형 빌드 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/x11-window-resize/`.

## 후속 실측: X11 창 unmap/remap(최소화·숨김) 중 녹화·이벤트 감지 연속성 (2026-12-27 20:01~20:32 KST)
- 대상: ffmpeg x11grab `-window_id`는 창이 unmap되면 `Cannot get the image data`(X_GetImage)로 종료돼 `record_x11` 세션이 끝나며 RAM GOP 버퍼가 사라지고, `pubg_events::run_screen_target`은 리더 종료를 실패로 누적해 이벤트 감지가 중단되던 경계.
- 수정: `xreplay::window_state`가 `GetGeometry`와 `GetWindowAttributes`의 `MapState::VIEWABLE`을 함께 읽고 `wait_window_state_change`가 250ms 간격으로 크기·매핑 상태를 감시한다. `record_x11`은 unmap 시 ffmpeg만 종료하고 같은 스크래치·RAM GOP 버퍼를 유지한 채 viewable 복귀까지 대기 후 재기동하며, `pubg_events::run_screen_target`은 unmap/remap에서 실패 카운트 없이 리더를 재기동한다.
- 실측(XWayland 24.1.6 + sway 1.10.1 headless, `xmessage` 제목 `PUBG Unmap`, `xdotool windowunmap`/`windowmap`): 녹화 `3→6 segments`·`alive_unmapped=true`·`alive_remapped=true`·`viewable_before=true`·`viewable_unmapped=true`·`viewable_remapped=true`, MP4 `206,237 B`/`5.366667 s`/H.264 `1280×560` `161 frames`·21프레임 평균 luma `245.50`; 이벤트 `alive_unmapped=true`·`alive_remapped=true`·`restarts=1`·`window=0x400020`; 두 ignored 테스트 각 `1 passed/0 failed`(8.40 s / 8.26 s). 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 26 ignored**(5.25 s), `cargo build --features custom-protocol` 성공(16.96 s), Node 22 `npm test` 58/58. 전 단계 pressure io avg10 최대 `17.30`·활성 대형 빌드 0, 잔류 sway/Xwayland/xmessage/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-hidden/`.

## 후속 실측: Wayland 출력 disable/enable 중 녹화·이벤트 감지 연속성 (2026-12-27 20:46~21:16 KST)
- 대상: Wayland 출력을 `disable`하면 기존 `WaylandCapture`의 wlr-screencopy 연결이 `failed_before_copy` 등으로 영구 무효화되는데, `record_wayland`는 오류를 세션 종료로 전파해 RAM GOP 버퍼를 잃고 2초 뒤 재시작했으며, `pubg_events::run_wayland_target`은 캡처 실패 5회 후 이벤트 감지를 멈추던 경계.
- 수정: `WaylandCapture::connect_and_capture`로 복귀한 출력에 새 screencopy 연결을 열고 첫 프레임을 확보한다. `record_wayland`는 출력 소실 시 기존 연결을 버리고 200ms→1s 백오프로 재연결하되 스크래치 디렉터리·RAM GOP 버퍼를 유지한 채 ffmpeg 인코더만 재기동한다. `run_wayland_target`도 출력 소실/크기 변경을 실패 카운트로 소비하지 않고 새 연결과 `FrameInfo`로 프레임 리더를 재기동한다.
- 실측(sway 1.10.1 headless `HEADLESS-1`, `weston-simple-shm`, `swaymsg -- output HEADLESS-1 disable`→3500ms→`enable`): 녹화 ignored `real_wayland_output_disable_resume_keeps_recording` **1 passed / 0 failed**(11.43 s) — `before_segments=3`→`after_segments=6`, `alive_disabled=true`·`alive_resumed=true`, MP4 `1,407,511 B`/`5.266667 s`/H.264 `1280×720` `158 frames`, 4fps 21프레임 평균 luma `86.37`; 이벤트 ignored `real_wayland_output_disable_keeps_event_detection` **1 passed / 0 failed**(5.92 s) — `alive_disabled=true`·`alive_resumed=true`·`restarts=1`·`output=HEADLESS-1`. 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 28 ignored**(5.53 s), `cargo build --features custom-protocol` 성공(16.93 s), Node 22 `npm test` 58/58. 전 단계 pressure io avg10 최대 `9.34`·활성 대형 빌드 0, 잔류 sway/Xwayland/weston-simple-shm/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-output-reconnect/`.
- 한계: sway headless 단일 출력의 3.5초 disable/enable만 실측했다. 실제 모니터 분리·재연결, 출력 소실 중 다른 출력으로의 창 이동, GNOME/KDE 포털 Wayland, 실제 PUBG/Proton/BattlEye Wayland 경기·게임 FPS는 미검증이다.

## 후속 실측: X11 창 destroy/recreate 중 녹화·이벤트 감지 연속성 (2026-12-27 21:16~21:42 KST)
- 대상: X11 게임이 표시 모드 전환이나 창 재초기화로 최상위 창을 destroy한 뒤 새 XID로 다시 만들면 `xreplay::record_x11`은 창 상태 `None`을 세션 종료로 처리해 RAM GOP 버퍼를 잃었고, `pubg_events::run_screen_target`은 `screen event target disappeared`로 이벤트 감지를 멈추던 경계.
- 수정: `xreplay::resolve_window(pid, kind)`가 같은 PID의 새 X11 창을 찾고, Wayland 혼합 세션에서는 sway XWayland view의 제목+`WM_CLASS` 유일 매칭으로 폴백한다. `record_x11`은 스크래치 디렉터리와 RAM GOP 버퍼를 유지한 채 250ms 간격으로 새 창을 기다려 ffmpeg 인코더만 재기동하고, `run_screen_target`은 `CaptureTarget::X11.window_id`를 새 창으로 갱신해 실패 카운트 없이 프레임 리더를 재기동한다.
- 실측(XWayland 24.1.6 + sway 1.10.1 headless, helper가 SIGUSR1 시 창 destroy→200ms→create): 녹화 `3→6 segments`·`window 0x400001→0x400004`·MP4 `203,986 B`/`6.000 s`/H.264 `1280×720`·`180 frames`·4fps 24프레임 평균 luma `86.77`; 이벤트 `window 0x400001→0x400005`·`replacements=1`·`restarts=1`·`alive_after=true`; 두 ignored 테스트 각 `1 passed/0 failed`(15.17 s / 6.58 s). 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 30 ignored**(5.46 s), `cargo build --features custom-protocol` 성공(16.29 s), Node 22 `npm test` 58/58. 전 단계 pressure io avg10 최대 `17.03`·활성 대형 빌드 0, 잔류 sway/Xwayland/x11-window-recreate/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/x11-window-recreate/`.
- 한계: `_NET_WM_PID`·제목·WM_CLASS를 게시하는 단일 XWayland helper 창만 실측했다. `_NET_WM_PID` 없는 창의 재생성, Xorg 실서버, 동일 PID 다중 창, 실제 PUBG/Proton/BattlEye 전체화면↔창모드·해상도 변경 중 창 재생성은 미검증이다.

## 후속 실측: Wayland 출력 간 창 이동 중 녹화·이벤트 감지 연속성 (2026-12-27 21:46~22:16 KST)
- 대상: Wayland 게임 창이 캡처 중 다른 출력으로 이동하면 기존 `WaylandCapture`가 이전 출력의 wlr-screencopy 연결을 계속 사용해 녹화·이벤트 감지가 잘못된 화면을 보던 경계.
- 수정: `WaylandCapture::output_matches_pid(pid)`가 sway IPC의 PID view 출력을 캡처 출력명과 비교하고(출력명 부재·조회 불가 시 기존 첫 출력 폴백 유지), `record_wayland`와 `run_wayland_target`이 1초마다 확인해 불일치 시 RAM GOP 버퍼 유지 인코더 재기동 / 실패 카운트 없는 프레임 리더 재기동으로 새 출력 연결을 연다.
- 실측(sway 1.10.1 headless 2출력 `HEADLESS-1` `#c02020`/`HEADLESS-2` `#2020c0`, `weston-simple-shm` 이동): 녹화 ignored `real_wayland_output_move_keeps_recording` **1 passed / 0 failed**(7.11 s) — `3→6 segments`, 출력 `HEADLESS-1→HEADLESS-2`, MP4 `703,719 B`/`5.066667 s`/H.264 `1280×720` `152 frames`, 디코딩 배경 RGB `190,32,31→31,31,190`(`samples=5`); 이벤트 ignored `real_wayland_output_move_keeps_event_detection` **1 passed / 0 failed**(3.57 s) — `restarts=1`·`alive_after=true`. 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **135 passed / 0 failed / 32 ignored**(5.23 s), `cargo build --features custom-protocol` 성공(15.06 s), Node 22 `npm test` 58/58. 전 단계 pressure io avg10 최대 `3.08`·활성 대형 빌드 0, 잔류 sway/Xwayland/weston-simple-shm/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-output-move/`.
- 한계: sway headless 2출력 간 단일 Wayland 클라이언트 이동만 실측했다. 1초 폴링 지연 동안 이전 출력을 잠시 기록할 수 있고, 물리 출력 hotplug·다중 창/PIP·GNOME/KDE 포털 Wayland·실제 PUBG/Proton/BattlEye Wayland 경기·게임 FPS는 미검증이다.

## 후속 실측: X11 동일 PID 다중 창 중 메인 창 선택 (2026-12-27 22:16~22:47 KST)
- 발견: `xreplay::window_for`가 `_NET_CLIENT_LIST`의 첫 게임 매칭 창을 즉시 반환해, 같은 PUBG PID가 636×333 메인 창 뒤에 116×53 오버레이 창을 만들자 최신 오버레이(`0x400002`)를 선택했다. pre-fix ignored 테스트는 `selected=0x400002`로 0.31초 만에 실패했다.
- 수정: `window_for`가 PID 소유 창의 `GetGeometry` 면적과 `MapState::VIEWABLE`을 수집해 최대 면적→viewable→낮은 XID 순으로 결정적으로 선택한다. PUBG는 매칭 창이 없을 때만 PID 소유 fallback을 같은 기준으로 고른다.
- 실측(XWayland 24.1.6 + sway 1.10.1 headless, 같은 PID·`WM_CLASS`의 636×333 파랑 메인 + 116×53 빨강 오버레이): 녹화 ignored `real_x11_multi_window_records_main` **1 passed / 0 failed**(4.12 s) — `selected=0x400001`·`segments=3`·MP4 `127,216 B`/`3.003000 s`/H.264 `1280×670` `90 frames`·RGB `30,31,190`(파랑); 이벤트 ignored `real_x11_multi_window_event_targets_main` **1 passed / 0 failed**(2.48 s) — `target=0x400001`·`restarts=0`·`alive_after=true`. 이미지 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **136 passed / 0 failed / 34 ignored**(6.31 s), `cargo build --features custom-protocol` 성공(21.60 s), Node 22 `npm test` 58/58. 전 단계 pressure io avg10 최대 `9.24`·활성 대형 빌드 0, 잔류 sway/Xwayland/x11-multi-window/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/x11-multi-window/`.
- 한계: XWayland headless의 X11 창 2개 경계만 실측했다. 실제 PUBG/Proton/BattlEye 오버레이·런처·숨김 창 조합, 다중 모니터/DPI, Xorg 실서버, Minecraft JVM 다중 창, Wayland 네이티브 다중 창/PIP는 미검증이다.

## 후속 실측: Wayland 네이티브 동일 PID 다중 창 중 메인 창 출력 선택 (2026-12-27 22:46~23:18 KST)
- 발견: `wayland_capture::find_view_for_pid`가 sway 트리의 첫 visible view를 반환해, 한 PID가 `HEADLESS-2`의 120×80 오버레이와 `HEADLESS-1`의 640×360 메인 창을 가질 때 pre-fix ignored 테스트가 `selected_output=HEADLESS-2`(area 9600)로 0.34초 만에 실패했다.
- 수정: PID의 모든 visible view에서 `rect` 면적과 sway node id를 수집해 최대 면적→낮은 node id 순으로 결정적으로 선택한다. visible view가 없을 때만 기존 invisible fallback을 사용하며 `connect_for_pid`·`output_matches_pid`가 같은 선택을 공유한다.
- 실측(sway 1.10.1 headless 2출력, `HEADLESS-1` 파랑·`HEADLESS-2` 빨강, 같은 PID의 640×360 메인 + 120×80 오버레이): 녹화 ignored `real_wayland_multi_window_records_main` **1 passed / 0 failed**(4.67 s) — `selected_output=HEADLESS-1`·`segments=3`·MP4 `88,761 B`/`3.000000 s`/H.264 `1280×720` `90 frames`·RGB `31,31,190`(파랑); 이벤트 ignored `real_wayland_multi_window_event_targets_main` **1 passed / 0 failed**(1.83 s) — `selected_output=HEADLESS-1`·`restarts=0`·`alive_after=true`. 이미지 열람 없이 ffprobe·픽셀 통계만 사용했다.
- 게이트: `cargo test` **137 passed / 0 failed / 36 ignored**(5.62 s), `cargo build --features custom-protocol` 성공(19.70 s), Node 22 `npm test` 58/58. 전 단계 pressure io avg10 최대 `15.82`·활성 대형 빌드 0, 잔류 sway/Xwayland/wayland-multi-window/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-multi-window/`.
- 한계: sway headless 2출력의 xdg_toplevel 2창만 실측했다. 실제 PUBG/Proton/BattlEye Wayland의 PIP·오버레이·숨김 창 조합, 다중 모니터 스케일/회전, GNOME/KDE 포털 Wayland, 게임 FPS는 미검증이다.

## 후속 실측: Linux CPU 오디오 기본 출력 sink 전환 추적 (2026-12-28 KST)
- 발견: Linux CPU 오디오가 녹화 시작 시 기본 sink monitor를 한 번만 고정해, PipeWire 1.4.2에서 기본 sink를 `fma`→`fmb`로 바꾸면 기존 `fma.monitor` 스트림이 남아 새 sink 오디오가 녹음되지 않았다. pre-fix ignored `recorder::xreplay::tests::real_linux_audio_capture_follows_default_sink_change` **0 passed / 1 failed**(10.49 s), MP4 `582,215 B`/`5.012729 s`/H.264 `1124×720` `150 frames`, AAC RMS `0.0`·무음 `21/21`·`440 Hz` 미검출(소스 RMS `2893.6`/`-21.08 dBFS`).
- 수정: `pulse_monitor` 단일 조회를 `current_pulse_monitor` + `AudioMonitor::discover`로 바꿔 ffmpeg Pulse 지원과 현재 monitor를 보관하고, 녹화 중 1초마다 기본 sink를 폴링한다. 변경 시 RAM GOP/scratch를 유지한 채 ffmpeg 인코더만 재기동하며 `@DEFAULT_SINK@` 같은 pseudo sink는 거부한다. X11·Wayland 공용 경로에 반영했다.
- 실측(PipeWire 1.4.2 + WirePlumber + Xvfb X11, null sink `fma`→`fmb`, 440 Hz 소스): post-fix ignored **1 passed / 0 failed**(11.01 s), 로그 `[clips] Pulse default sink changed; reopening the encoder`, MP4 `651,213 B`/`5.003396 s`/H.264 `1124×720` `150 frames`, AAC 48 kHz 2ch RMS `2701.8`/`-21.68 dBFS`·`440 Hz`·loud `18`/silent `2`·AV delta `0.0096 s`; PulseAudio 서버 회귀 **1 passed / 0 failed**(11.41 s), MP4 `624,636 B`/`5.030938 s`, AAC RMS `1858.6`/`-24.93 dBFS`·`440 Hz`·AV delta `0.0309 s`. 이미지 직접 열람 없이 ffprobe·오디오/픽셀 통계만 사용했다.
- 게이트: `cargo test` **137 passed / 0 failed / 37 ignored**(5.22 s), `cargo build --features custom-protocol` 성공(14.66 s), Node 22 `npm test` 58/58. 각 단계 pressure io avg10 `16.80/16.47/14.69`·활성 대형 빌드 0, 잔류 프로세스 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/linux-audio-pipewire-sink/`(+ PulseAudio 회귀 `/mnt/ssd120/evidence/fullmoon-pubg/linux-audio-sink-switch/post-fix/`).
- 한계(정직): 격리 PipeWire/PulseAudio null sink + Xvfb X11 실측만 수행했다. 실제 PUBG/Proton/BattlEye 오디오, 물리 장치 교체·Bluetooth·WirePlumber 정책, Wayland 캡처 중 sink 전환은 미검증이다. 1초 폴링 지연 동안 수 초 이내 구간이 손실될 수 있다.

## 후속 실측: Wayland 캡처 중 Linux 기본 출력 sink 전환 (2026-12-28 KST)
- 대상: `record_wayland`가 오디오 sink 변경 시 RAM GOP/scratch는 유지하지만 `WaylandPumpExit::Stopped`가 캡처 연결을 반환하지 않아 연결을 폐기하고 200ms 백오프 재연결 경로를 타던 경계. 또한 ffmpeg 종료 중 pump의 pipe write 오류가 stop 상태에서도 전체 녹화 실패로 전파될 수 있었다.
- 수정: `WaylandPumpExit::Stopped(WaylandCapture)`로 중지 시에도 캡처 연결을 반환해 sink 변경 뒤 `next_capture`로 재사용한다. stop 중 pipe write 오류는 정상 중지로 처리하고, 테스트 전용 연결 카운터로 sink 변경 후 연결 수 1을 검증한다.
- 실측(sway 1.10.1 headless 1출력 `HEADLESS-1`, PipeWire 1.4.2 + WirePlumber, null sink `fma`→`fmb`, 440Hz, XWayland 비활성): ignored `real_wayland_audio_capture_follows_default_sink_change` **1 passed / 0 failed**(10.88 s) — `initial_sink=fma next_sink=fmb idle_segments=2 segments=5 connections=1`, MP4 `1,366,931 B`/`5.003646 s`/H.264 `1280×720` `150 frames`, AAC 48 kHz 2ch RMS `2648.3`/`-21.85 dBFS`·`440 Hz`·loud `17`/silent `3`·AV delta `0.0094 s`, 로그 `Pulse default sink changed; reopening the encoder`. 수정 전 동일 end-to-end 실행은 `1,338,108 B`/`5.002854 s`·RMS `2701.8`(10.90 s, 1 passed)로 캡처 자체는 동작했으나 sink 변경 뒤 캡처 연결을 재생성하는 경로를 탔고, 수정 후 `connections=1`을 실측했다. 이미지 열람 없이 ffprobe·오디오/픽셀 통계만 사용했다.
- 게이트: `cargo test` **137 passed / 0 failed / 38 ignored**(5.26 s), `cargo build --features custom-protocol` 성공(16.36 s), Node 22 `npm test` 58/58. 각 단계 pressure io avg10 `4.87/5.25/4.66/2.98/15.99`·활성 대형 빌드 0, 잔류 프로세스 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-audio-sink-switch/`.
- 한계(정직): sway headless 1출력 + 격리 PipeWire null sink에서 XWayland 비활성 Wayland 클라이언트만 실측했다. Wayland 세션의 실제 PUBG/Proton/BattlEye, 물리 장치 교체·Bluetooth·WirePlumber 정책, 다중 출력/창 이동과 sink 전환 동시 발생, GNOME/KDE 포털 Wayland는 미검증이다. 1초 폴링 지연 동안 수 초 이내 구간이 손실될 수 있다.

## 후속 실측: Linux 오디오 기본 sink 변경 반응 지연 제거 (2026-12-28 KST)
- 대상: `AudioMonitor::wait_for_change`가 1초 sleep 폴링만 사용해 기본 sink 전환 후 최대 1초 동안 이전 monitor를 계속 녹음하던 경계. pre-fix ignored `real_linux_audio_monitor_reacts_to_default_sink_change` **0 passed / 1 failed**(2.63 s), `switch_to_wake_ms=988`·`wait_total_ms=1040`(PipeWire 1.4.2 + WirePlumber, `fma`→`fmb`).
- 수정: `AudioMonitor::discover`에서 `pactl subscribe` 이벤트 스트림을 유지하고, `wait_for_change`가 서버 이벤트 수신 시 즉시 `current_pulse_monitor()`를 재조회한다. 이벤트 스트림을 사용할 수 없을 때만 기존 1초 폴백을 유지한다.
- 실측(PipeWire 1.4.2 + WirePlumber null sink `fma`→`fmb` / PulseAudio 15 null sink `fma`→`fmb`): post-fix ignored **1 passed / 0 failed** — PipeWire 0.45 s·PulseAudio 0.48 s, 두 서버 모두 `switch_to_wake_ms=24`·`wait_total_ms=275`·`device=fmb.monitor`. end-to-end Wayland 회귀 `real_wayland_audio_capture_follows_default_sink_change` **1 passed / 0 failed**(13.34 s) — MP4 `1,299,596 B`/`5.009833 s`/H.264 `1280×720` `150 frames`·AAC RMS `2214.9`/`-23.40 dBFS`·`440 Hz`·AV delta `0.0018 s`·`connections=1`. 이미지 열람 없이 ffprobe·오디오/픽셀 통계만 사용했다.
- 게이트: `cargo test` **137 passed / 0 failed / 39 ignored**(5.69 s), `cargo build --features custom-protocol` 성공(30.61 s), Node 22 `npm test` 58/58. 각 단계 pressure io avg10 `5.69/11.71/10.85/10.27/5.89`·활성 대형 빌드 0, 잔류 프로세스 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/audio-sink-event-latency/`.
- 한계(정직): 격리 PipeWire/PulseAudio null sink의 단일 전환만 실측했다. 실제 PUBG/Proton/BattlEye, 물리 장치 교체·Bluetooth·WirePlumber 정책, `pactl subscribe` 이벤트가 없는 서버의 1초 폴백 지연, 다중 출력/창 이동과 sink 전환 동시 발생, Windows/macOS는 미검증이다.

## 후속 실측: Linux 오디오 기본 sink 제거·동명 재생성 복구 (2026-12-28 KST)
- 발견: 기본 sink가 사라지면 PulseAudio `pactl info`의 `Default Sink: (null)`을 `usable_sink`가 유효 sink로 통과시켜 `(null).monitor`로 ffmpeg를 재기동하려 했고, pre-fix 실행에서 `[in#1/pulse] Error during demuxing: Generic error in an external library`가 발생했다(MP4 `92,791 B`/`5.033875 s`/H.264 `1280×640` `150 frames`·AAC RMS `2692.5`·`440 Hz` — 다음 sink에서 우연히 회복). `(null)`을 거부한 뒤에도 이름만 비교하는 `wait_for_change`는 같은 이름으로 재생성된 sink를 변경으로 보지 않아 무음이 지속됐다. 이름-only pre-fix ignored `real_linux_audio_capture_resumes_after_default_sink_recreate` **0 passed / 1 failed**(17.76 s), MP4 `28,748 B`/`5.000 s`/H.264 `1280×640` `150 frames`, AAC `0.256 s`·RMS `0.0`·무음 `2/2`·`440 Hz` 미검출.
- 수정: `usable_sink`가 `(null)`을 거부하고 `current_pulse_monitor_identity`가 `pactl list short sinks`의 sink index를 함께 추적한다. `wait_for_change`는 이름·index 변경 시 즉시 반환하고, 기본 sink가 없는 순간에도 반환해 RAM GOP/scratch를 유지한 채 영상 전용으로 재기동하며, 같은 이름 sink가 나타나면 오디오를 재연결한다. `short_sink_listing_tracks_the_default_sink_index`·`pulse_info_fallback_finds_the_default_sink` 단위 테스트와 ignored E2E를 추가했다.
- 실측(PipeWire 1.4.2 + WirePlumber 0.5.8 / PulseAudio 17.0, Xvfb X11 + 레포 밖 `x11-window-recreate` helper, null sink `fma` 제거→동명 재생성, 440 Hz): PipeWire **1 passed / 0 failed**(9.85 s), `initial_index=52`→`recreated_index=313`, `idle_segments=2`→`segments=5`, MP4 `95,200 B`/`5.025167 s`/H.264 `1280×640` `150 frames`, AAC 48 kHz 2ch RMS `2520.0`/`-22.28 dBFS`·peak `5008`/`-16.32 dBFS`·`440 Hz`·AV delta `0.0252 s`; PulseAudio **1 passed / 0 failed**(12.48 s), `initial_index=0`→`recreated_index=1`, MP4 `95,828 B`/`5.034979 s`/H.264 `1280×640` `150 frames`, AAC 48 kHz 2ch RMS `2764.8`/`-21.48 dBFS`·peak `4297`/`-17.65 dBFS`·`440 Hz`·AV delta `0.035 s`; 두 서버 모두 `alive_after=true`. 이미지 열람 없이 ffprobe·오디오/픽셀 통계만 사용했다.
- 회귀: `real_linux_audio_monitor_reacts_to_default_sink_change` **1 passed / 0 failed** — PipeWire `switch_to_wake_ms=46`·`wait_total_ms=297`, PulseAudio `20`·`270`, `device=fmb.monitor`.
- 게이트: `cargo test` **138 passed / 0 failed / 40 ignored**(5.27 s), `cargo build --features custom-protocol` 성공(22.62 s), Node 22 `npm test` 58/58. 각 단계 pressure io avg10 최대 `12.21`·활성 대형 빌드 0, 잔류 PipeWire/WirePlumber/PulseAudio/pactl subscribe/Xvfb/xfwm4/ffmpeg 0·테스트 생성 `/dev/shm/fmrs-*` 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/linux-audio-sink-recreate/`.
- 한계(정직): 격리 null sink를 같은 이름으로 재생성한 단일 서버 경계만 실측했다. 실제 PUBG/Proton/BattlEye, 물리 장치 교체·Bluetooth·WirePlumber 정책, 서버 재시작, 다중 출력/창 이동과 동시 발생, Windows/macOS는 미검증이다.

## 후속 실측: Linux 오디오 서버 재시작 후 이벤트 스트림 재연결 (2026-12-28 KST)
- 대상: `pactl subscribe`가 PulseAudio 서버 재시작으로 EOF를 내면 `wait_for_pulse_event`가 `pending()`으로 영구 대기해 dead stream을 계속 보관하고, 이후 sink 전환 감지가 1초 폴링으로만 동작하던 경계. `pactl subscribe` 시작 자체가 실패한 경우에도 영구 폴백이었다.
- 수정: `wait_for_pulse_event`가 EOF/읽기 오류 시 dead `PulseEventStream`을 버리고 `false`를 반환하고, `wait_for_change`가 이벤트 스트림이 없으면 200ms→1s 상한 백오프로 `pactl subscribe`를 재생성한다(재연결 성공 시 200ms로 초기화). 1초 폴백 폴링은 유지한다.
- 실측(격리 PulseAudio 17.0 서버 SIGKILL→재시작, null sink `fma`/`fmb` 재생성): pre-fix ignored `real_linux_audio_monitor_recovers_after_pulse_server_restart` **0 passed / 1 failed**(2.29 s) — `phase=down fallback_ms=756 fallback_wait_total_ms=1008`, 재시작 후 `pactl subscribe was not re-established`(dead child 보관). post-fix **1 passed / 0 failed**(2.15 s) — `fallback_ms=9`·`fallback_wait_total_ms=260`, `resync_wait_total_ms=1411 subscription_alive=true`, `switch_to_wake_ms=17`·`wait_total_ms=268`·`device=fmb.monitor`. 이미지 열람 없이 수치만 사용했다.
- 회귀: `real_linux_audio_monitor_reacts_to_default_sink_change` PulseAudio `switch_to_wake_ms=18`·`wait_total_ms=270`, PipeWire `26`·`276`; `real_linux_audio_capture_resumes_after_default_sink_recreate` **1 passed / 0 failed**(11.79 s) — `initial_index=0`→`recreated_index=1`, `idle_segments=2`→`segments=5`, MP4 `91,065 B`, AAC RMS `2656.2`, `alive_after=true`.
- 게이트: `cargo test` **138 passed / 0 failed / 41 ignored**(5.27 s), `cargo build --features custom-protocol` 성공(15.51 s), Node 22 `npm test` 58/58. 각 단계 pressure io avg10 최대 `7.69`·활성 대형 빌드 0, 잔류 PulseAudio/PipeWire/WirePlumber/pactl subscribe/Xvfb/xfwm4/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/linux-audio-server-restart/`.
- 한계(정직): 격리 PulseAudio 단일 서버의 SIGKILL 재시작과 이벤트 스트림 재연결만 실측했다. 실제 PUBG/Proton/BattlEye, 물리 장치 교체·Bluetooth·WirePlumber 정책, PipeWire 서버 재시작, 다중 출력/창 이동과 동시 발생, Windows/macOS는 미검증이다. 서버가 내려간 동안과 재연결 전 1초 폴링 구간은 영상 전용으로 녹화된다.

## 후속 실측: X11 동일 PID 최소화 대형 창과 viewable 메인 창 선택 (2026-12-28 KST)
- 대상: `window_for`의 `preferred_window`가 면적을 viewability보다 먼저 비교해, 같은 PID의 큰 창이 최소화(비-viewable) 상태여도 `_NET_CLIENT_LIST`에 남아 있으면 viewable 메인 창 대신 선택되던 경계. 선택된 창이 비-viewable이면 `record_x11`이 그 창만 기다리며 녹화가 시작되지 않았다.
- 수정: `preferred_window`를 viewable 우선 → 면적 → 낮은 id 순으로 정렬한다. viewable 후보가 없을 때만 비-viewable 중 최대 면적을 고르는 기존 폴백은 유지한다. `recorder`/`pubg_events`가 공유하는 `window_for`/`resolve_window` 경로에 적용된다.
- 실측(Xvfb 1280×720 + xfwm4, 같은 PID X11 창 800×600 최소화 + 400×300 viewable, `_NET_CLIENT_LIST` 유지 확인): pre-fix ignored `real_x11_minimized_larger_window_records_viewable_main` **0 passed / 1 failed**(0.12 s) — `big=0x600001:800x600 main=0x600002:400x300 selected=0x600001`. post-fix **1 passed / 0 failed**(4.06 s) — `selected=0x600002`, `segments=3`, MP4 `81,324 B`, RGB `31,31,190`(파랑 메인). 이미지 열람 없이 수치만 사용했다.
- 회귀: `real_x11_multi_window_records_main`(XWayland 24.1.6 + sway headless, 두 창 모두 viewable) **1 passed / 0 failed**(4.69 s) — `overlay=0x400002:116x53 main=0x400001:636x333 selected=0x400001`, `segments=3`, MP4 `127,220 B`, RGB `30,31,190`.
- 게이트: `cargo test` **138 passed / 0 failed / 42 ignored**(6.60 s), `cargo build --features custom-protocol` 성공(28.08 s), Node 22 `npm test` 58/58. 각 단계 pressure io avg10 최대 `8.45`·활성 대형 빌드 0, 잔류 Xvfb/xfwm4/sway/Xwayland/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/x11-hidden-multi-window/`.
- 한계(정직): Xvfb+xfwm4에서 같은 PID·`_NET_WM_PID` 보유 창의 최소화 경계만 실측했다. `_NET_WM_PID` 없는 XWayland 창은 제목+`WM_CLASS`(`window_by_match`) 경로이며 숨김 창 면적/가시성 정렬은 미검증이다. 실제 PUBG/Proton/BattlEye 오버레이·런처·숨김 창 조합, Xorg 실서버, 다중 모니터/DPI 차이는 미검증이다.

## 후속 실측: XWayland `_NET_WM_PID` 없는 중복 제목·클래스 창 viewable 우선 선택 (2026-12-28 04:01~04:33 KST)
- 대상: `window_by_match`가 동일 제목·동일 `WM_CLASS` 후보가 2개 이상이면 유일 매칭이 아니라고 보고 `None`을 반환해 Wayland 전체 출력 캡처로 폴백하던 경계. 큰 보조 창이 최소화되어도 `_NET_CLIENT_LIST`에 남아 있으면 실패했다.
- 수정: `window_by_match`가 각 후보의 geometry 면적과 `MapState::VIEWABLE`을 수집해 `window_for`와 같은 `preferred_window`(viewable 우선→면적→낮은 id) 순위로 선택한다. 제목+`WM_CLASS` 일치 후보 중 viewable 메인 창을 결정적으로 고른다.
- 실측(Xvfb 1280×720 + xfwm4, `_NET_WM_PID` 없는 800×600 최소화 창 `0x400001` + 400×300 viewable 창 `0x400002`, 제목 `PUBG Duplicate`, 동일 `WM_CLASS`): pre-fix ignored `real_x11_pidless_minimized_duplicate_selects_viewable` **0 passed / 1 failed**(0.12 s) — `selected=None`. post-fix **1 passed / 0 failed**(3.99 s) — `selected=0x400002`, `segments=3`, MP4 `78,850 B`, RGB `31,31,190`(파랑).
- 회귀: `real_xwayland_duplicate_title_window`(XWayland 24.1.6 + sway headless, 중복 제목·다른 `WM_CLASS`, PID 프로퍼티 없음) **1 passed / 0 failed**(7.73 s) — `ready_ms=649`, `window=0x800020`, `bytes=201,809`, `segments=6`, `frames=24`, `mean_luma=245.44`.
- 게이트: `cargo test` **138 passed / 0 failed / 43 ignored**(7.26 s), `cargo build --offline --features custom-protocol` 성공(29.06 s), Node 22 `npm test` 58/58. probe/final pressure io avg10 최대 `18.53`·활성 대형 빌드 0, 이 레인 잔류 프로세스 0(타 레인 Xvfb `:101`은 유지). 증거 `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-pidless-hidden/`.
- 한계(정직): Xvfb+xfwm4에서 만든 `_NET_WM_PID` 없는 동일 제목·동일 `WM_CLASS` 2창 경계만 실측했다. 실제 XWayland 최소화 중복 창, Xorg 실서버, 실제 PUBG/Proton/BattlEye 오버레이·런처 조합, 다중 모니터/DPI는 미검증이다.

## 후속 실측: XWayland 교차 PID 동일 제목·클래스 창 exact sway window id 선택 (2026-12-28 05:16~05:36 KST)
- 대상: `_NET_WM_PID` 없는 두 XWayland 창이 서로 다른 PID인데 제목·`WM_CLASS`가 같으면 `window_by_match`가 PID를 구분하지 못해 더 큰 decoy 창을 선택하던 경계.
- 수정: `wayland_capture::sway_x11_window_for_pid`가 sway IPC 트리에서 해당 PID가 소유한 고유 X11 `window` ID를 읽고, `xreplay::resolve_window`/`select_backend`와 `pubg_events::select_linux_target`이 X11 상태가 유효한 exact ID를 우선 사용한다. 같은 PID에 PID-less 창이 여럿이면 exact 선택을 포기하고 기존 viewable 우선→면적→낮은 id 제목+`WM_CLASS` 폴백을 유지한다.
- 실측(Debian `xwayland` 24.1.6 + sway 1.10.1 headless `1280×720`, `_NET_WM_PID` 없는 720×405 빨강 decoy PID와 480×270 파랑 target PID가 제목 `PUBG Duplicate`·`WM_CLASS fullmoon-target/fullmoon-target` 공유): pre-fix 녹화 ignored `real_xwayland_cross_pid_duplicate_selects_sway_window` **0 passed / 1 failed**(4.57 s) — `target=0x600001:480x270 decoy=0x400001:720x405 selected=0x400001`, RGB `189,31,30`(빨강 decoy); 이벤트 ignored `real_xwayland_cross_pid_duplicate_event_targets_sway_window` **0 passed / 1 failed**(0.14 s) — `target=0x400001 decoy=0x600001 selected=0x600001`. post-fix 녹화 **1 passed / 0 failed**(4.40 s) — `selected=0x600001`, `ready_ms=27`, `segments=3`, MP4 `11,790 B`/`3.003 s`/H.264 `1280×720` `90 frames`, RGB `31,31,190`(파랑 target); 이벤트 **1 passed / 0 failed**(0.13 s) — `selected=0x600001`, `ready_ms=24`. 이미지 열람 없이 수치만 사용했다.
- 회귀: 3.13 XWayland 중복 제목·다른 `WM_CLASS` 녹화/이벤트 **각 1 passed / 0 failed**(8.97 s/0.57 s) — `ready_ms=551/560`, `bytes=208,754`, `segments=6`, `frames=24`, `mean_luma=245.73`.
- 게이트: `cargo test` **138 passed / 0 failed / 45 ignored**(5.23 s), `cargo build --offline --features custom-protocol` 성공(20.02 s), Node 22 `npm test` 58/58(1035 ms). 전 단계 pressure io avg10 최대 `18.96`·활성 대형 빌드 0, 이 레인 잔류 sway/Xwayland/helper/xmessage/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-sway-window-id/`.
- 한계(정직): sway IPC가 PID별 X11 `window` ID를 제공하는 단일 XWayland 창 경계만 실측했다. 같은 PID의 PID-less 다중 창, sway 외 compositor, Xorg 실서버, 실제 PUBG/Proton/BattlEye 다중 창·다중 모니터/DPI는 미검증이다.


## 후속 실측: XWayland 같은 PID PID-less 다중 창 + 타 PID decoy에서 sway window id 순위 선택 (2026-12-28 05:46~06:57 KST)
- 대상: sway IPC로 PID의 X11 `window` ID를 하나만 기대던 경로가 같은 PID의 PID-less 창이 2개(480×270 메인 + 240×135 오버레이)면 exact 선택을 포기하고 `window_by_match`로 폴백해, 같은 제목·`WM_CLASS`를 공유하는 다른 PID의 720×405 decoy를 선택하던 경계.
- 수정: `wayland_capture::sway_x11_windows_for_pid`가 PID 소유 고유 X11 `window` ID 집합을 수집하고, `xreplay::sway_x11_window_for_pid`가 X11 상태를 읽어 `preferred_window`(viewable 우선→면적→낮은 id) 순위로 선택한다. `xreplay::resolve_window`/`select_backend`와 `pubg_events::select_linux_target`이 이 경로를 우선 사용하고 exact 후보가 없을 때만 기존 title/`WM_CLASS` 폴백을 유지한다.
- 실측(Debian `xwayland` 24.1.6 + sway 1.10.1 headless `1280×720`, `_NET_WM_PID` 없는 target PID 창 2개 480×270 파랑·240×135 초록 + decoy PID 창 720×405 빨강, 제목 `PUBG Duplicate`·`WM_CLASS fullmoon-target/fullmoon-target` 공유): pre-fix 녹화 ignored `real_xwayland_multi_window_cross_pid_decoy_selects_own_main` **0 passed / 1 failed**(4.65 s) — `selected=0x600001`(decoy), RGB `189,31,30`; 이벤트 ignored `real_xwayland_multi_window_cross_pid_decoy_event_targets_own_main` **0 passed / 1 failed**(0.45 s) — `selected=0x600001`. post-fix 녹화 **1 passed / 0 failed**(8.36 s) — `selected=0x400001`, `ready_ms=27`, `segments=3`, MP4 `11,794 B`/`3.000000 s`/H.264 `1280×720` `90 frames`, RGB `31,31,190`(파랑 target); 이벤트 **1 passed / 0 failed**(0.52 s) — `selected=0x600001`, `ready_ms=27`(같은 PID의 viewable 창 중 최대 면적 메인). 이미지 열람 없이 수치만 사용했다.
- 회귀: 3.28 교차 PID 단일 창 녹화/이벤트 **각 1 passed / 0 failed**(5.15 s/0.15 s) — `selected=0x600001`, `ready_ms=27/28`, MP4 `12,310 B`, RGB `31,31,190`.
- 게이트: `cargo test` **138 passed / 0 failed / 47 ignored**(5.69 s), `cargo build --offline --features custom-protocol` 성공(17.76 s), Node 22 `npm test` **58 passed / 0 failed**(1290.8 ms). 전 단계 pressure io avg10 최대 `19.15`·활성 대형 빌드 0, 잔류 sway/Xwayland/helper/xmessage/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/xwayland-sway-window-set/`(약 256K).
- 한계(정직): sway IPC가 PID별 X11 `window` ID를 제공하는 단일 XWayland 세션에서 같은 PID 2창 + 타 PID decoy 경계만 실측했다. 실제 PUBG/Proton/BattlEye 다중 창, sway 외 compositor, Xorg 실서버, 다중 모니터/DPI는 미검증이다.

## 후속 실측: Wayland 다중 출력(다른 해상도·오프셋·스케일)에서 PUBG ROI 좌표 정합성 (2026-12-28 07:46~08:26 KST)
- 대상: 네이티브 Wayland 이벤트 감지가 출력 전체(640×360)를 받는데 `Vision`이 프레임을 게임 창 자체로 가정해 320×180 캐논 `FEED_ROI`/`CENTER_ROI`를 그대로 읽어, 게임 창이 다른 해상도·오프셋·스케일의 출력 일부만 차지하면 킬피드/센터 배너 ROI가 창 밖을 가리키던 경계.
- 수정: `wayland_capture::view_fraction_in_output`이 sway `get_tree` 뷰 `rect`와 `get_outputs` 출력 `rect`(둘 다 논리 좌표라 scale 독립)로 출력 내 창 비율을 계산하고, `pubg_events::canonical_content_rect`/`map_roi`가 이를 320×180 캐논 사각형으로 옮겨 두 ROI를 창 콘텐츠 안에 매핑한다. `run_wayland_target`은 시작 시(`spawn_blocking`)와 1초마다 `sway_content_fraction_for_pid`로 창 사각형을 갱신하고 일시적 IPC 실패 시 마지막 값을 유지하며, 사각형이 바뀌면 `Vision` 베이스를 재시드한다. X11 경로는 `analyse_stream(..., None)`으로 기존 ROI를 유지한다.
- 실측(sway 1.10.1 headless 2출력: `HEADLESS-1` 1600×900@(0,0) scale 1, `HEADLESS-2` 1280×720@(1600,0) scale 2 → 논리 640×360; 네이티브 Wayland helper 창 480×270을 전역 (1760,90)에 배치 → fraction `(0.25,0.25,0.75,0.75)`·canonical content `{x:80,y:45,w:240,h:135}`; helper는 GO 후 창 자체의 320×180 캐논 우상단에 킬피드 행 ALPHA/BETA+금색 headshot+GAMMA/DELTA를 그림): pre-fix(매핑 없이 출력 전체 ROI) ignored `real_wayland_offset_scaled_window_roi_detects_kill` **0 passed / 1 failed**(10.52 s) — `no kill-feed event detected inside the offset/scaled output window`; post-fix **1 passed / 0 failed**(3.14 s) — `wayland_offset_scaled_roi_event output=HEADLESS-2 target=1280x720 select_ms=49 detected=Some("headshot") elapsed_ms=2297`. 이미지 열람 없이 수치만 사용했다.
- 회귀: 3.19 Wayland 출력 이동 녹화 **1 passed / 0 failed**(6.96 s) — `segments 3→6`, RGB `189,31,30→31,31,190`, MP4 `707,940 B`/`5.033333 s`/H.264 `1280×720` `151 frames`; 이벤트 `real_wayland_output_move_keeps_event_detection` **1 passed / 0 failed**(4.70 s) — `restarts=1 alive_after=true`.
- 게이트: `cargo test` **143 passed / 0 failed / 48 ignored**(5.69 s), `cargo build --offline --features custom-protocol` 성공(25.87 s), Node 22 `npm test` **58 passed / 0 failed**(1190.1 ms). 전 단계 게이트 pressure io avg10 < 20(로그상 통과값 최대 17.51, 세션 관측 최대 18.93)·활성 대형 빌드 0, 이 레인 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/multi-monitor-roi/`(약 1.8 MB).
- 한계(정직): sway headless 2출력에서 네이티브 Wayland 창 1개와 합성 킬피드 helper로만 실측했다. 실제 PUBG/Proton/BattlEye Wayland 게임, XWayland/Xorg 다중 모니터, 물리 모니터 hotplug·회전·fractional scale, 게임 중 창 이동/전체화면 전환과 ROI 재시드, GNOME/KDE 포털 Wayland는 미검증이다. X11 `x11grab -window_id` 경로는 코드상 `content=None`으로 기존 ROI를 유지하지만 별도 다중 모니터 E2E는 실측하지 않았다.

## 후속 실측: Wayland 출력 회전(90/180/270)·fractional scale 1.5 PUBG ROI 정합성 (2026-12-28 08:31~09:29 KST)
- 대상: `wlr-screencopy`가 회전 출력을 모드 크기 비회전 버퍼로 반환해 3.30의 논리 fraction/ROI 매핑이 transform 90/180/270에서 창 위치와 HUD 방향을 모두 틀리던 경계. rot90 pre-fix는 content `Rect {x:71,y:13,w:213,h:38}`로 잘못 매핑돼 ignored E2E **0 passed / 1 failed**(10.53 s)였다.
- 수정: `wayland_capture`가 sway `get_outputs`의 `transform`을 읽어 `buffer_fraction`/`transform_rotation`으로 버퍼 방향 fraction+회전각을 계산하고(미지원 mirrored/flipped는 `None` 폴백), `pubg_events::ContentMap`이 HUD 좌표를 회전 사상하며 `Vision::feature`가 640×360 프레임을 창의 upright 320×180 축으로 직접 샘플링한다. 시작·1초 폴링 모두 회전을 전달하고 X11 경로는 `content=None` ROIs를 유지한다.
- 실측(sway 1.10.1 headless 2출력, helper 480×270@logical (160,90), wlr-screencopy bbox 수치): rot90 bbox `(920,160..1189,639)`→content `{230,40,68,120,90}`·`select_ms=49`·`detected=Some("headshot")`·`elapsed_ms=2097`; rot180 bbox `(640,360..1119,629)`→`{160,90,120,68,180}`·`select_ms=51`·`elapsed_ms=2301`; rot270 bbox `(90,80..359,559)`→`{23,20,67,120,270}`·`select_ms=48`·`elapsed_ms=2297`; 회전 3종 ignored E2E **각 1 passed / 0 failed**. rot0 회귀 content `{40,23,120,67,0}`·`select_ms=50`·`elapsed_ms=2499` **1/0**; fractional scale 1.5(target `1920×1080`, bbox `(240,135..959,539)`) `select_ms=64`·`elapsed_ms=2312` **1/0**.
- 게이트: `cargo test` **145 passed / 0 failed / 48 ignored**(5.66 s; 신규 2 tests), `cargo build --offline --features custom-protocol` 성공(23.59 s), Node 22 `npm test` **58 passed / 0 failed**(826.8 ms), `npm run build` 성공(2.38 s). 전 단계 pressure io avg10 < 20(세션 관측 최대 18.65)·활성 대형 빌드 0, 이 레인 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/fractional-scale-rot/`(약 264K).
- 한계(정직): sway headless 2출력의 합성 킬피드 helper 창 1개로만 실측했다. 실제 PUBG/Proton/BattlEye Wayland, 물리 모니터 회전·hotplug, 1.25 등 1.5 외 fractional scale, mirrored/flipped transform(코드상 `None` 폴백), XWayland/Xorg 다중 모니터, GNOME/KDE 포털, 게임 중 창 이동·전체화면 전환과 ROI 재시드는 미검증이다.

## 후속 실측: Wayland flipped transform(flipped/flipped-90/flipped-180/flipped-270) PUBG ROI 정합성 (2026-12-28 10:16~10:24 KST)
- 대상: `sway get_outputs`의 flipped transform 4종을 3.31 `buffer_fraction`/`transform_rotation`이 `None`으로 폴백해 Wayland 이벤트 ROI가 창 내용 대신 출력 전체를 가리키던 경계. pre-fix ignored E2E 4종 모두 `fraction=None content=None` **0 passed / 1 failed**(10.30~10.42 s).
- 수정: `wayland_capture`가 flipped 4종의 버퍼 방향 fraction과 `(rotation, flipped)`를 계산하고 `pubg_events::ContentMap`이 flipped 회전·반전 축으로 HUD 좌표를 샘플링한다. 시작·1초 폴링에 그대로 전달되며 X11 `content=None` 경로는 유지한다.
- 실측(sway 1.10.1 headless 2출력, helper 480×270@logical (160,90), wlr-screencopy bbox 수치): flipped `(640,90..1119,359)`→content `{160,23,120,67,0,flipped:true}`·`select_ms=48`·`elapsed_ms=2496`; flipped-90 `(920,80..1189,559)`→`{230,20,68,120,90,true}`·`select_ms=47`·`elapsed_ms=2293`; flipped-180 `(160,360..639,629)`→`{40,90,120,68,180,true}`·`select_ms=47`·`elapsed_ms=2294`; flipped-270 `(90,160..359,639)`→`{23,40,67,120,270,true}`·`select_ms=49`·`elapsed_ms=2298`. post-fix ignored E2E 4종 **각 1 passed / 0 failed**(3.09~3.17 s, 모두 `detected=Some("headshot")`). unflipped rot90 회귀 `{230,40,68,120,90,flipped:false}`·`select_ms=50`·`elapsed_ms=2300` **1/0**(3.15 s).
- 게이트: `cargo test` **146 passed / 0 failed / 48 ignored**(5.23 s; 신규 1 test), `cargo build --offline --features custom-protocol` 성공(21.40 s), Node 22 `npm test` **58 passed / 0 failed**(1029.4 ms), `npm run build` 성공(1.98 s). 전 단계 pressure io avg10 < 20(세션 최대 19.54)·활성 대형 빌드 0, 이 레인 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-flipped-transforms/`(약 352K).
- 한계(정직): sway headless 2출력의 합성 킬피드 helper 창 1개로만 실측했다. 실제 PUBG/Proton/BattlEye Wayland, 물리 모니터 회전·hotplug, 1.25 등 1.5 외 fractional scale, XWayland/Xorg 다중 모니터, GNOME/KDE 포털, 게임 중 창 이동·전체화면 전환과 ROI 재시드는 미검증이다.

## 후속 실측: Wayland partially offscreen 창 PUBG HUD ROI 정합성 (2026-12-28 10:45~11:10 KST)
- 대상: `canonical_content_rect`가 fraction을 0..320/180으로 먼저 clamp해 출력 밖으로 일부 나간 창의 `ContentMap` 폭·위치가 잘리고 HUD ROI가 창 표면 대신 잘린 경계에 붙던 경계. 1280×720 출력에 480×270 helper를 logical (-240,90)에 배치하면 fraction `(-0.1875,0.125,0.375,0.375)`·pre-fix content `{x:0,y:23,w:60,h:67}`로 금색 headshot 표식을 놓쳐 pre-fix ignored E2E **0 passed / 1 failed**(3.09 s, `Some("kill")` vs `Some("headshot")`).
- 수정: `ContentMap` 좌표를 부호 있는 미클리핑 `i32`로 보존하고 `canonical_content_rect`는 프레임과 겹치는 경우에만 전체 창 기하를 반환한다. `map_roi`는 매핑 bbox를 캐논 프레임과 교집합해 부분 가시 ROI를 허용하며, 샘플별 프레임 경계 검사가 화면 밖 픽셀을 건너뛴다. 단위 테스트 `vision_maps_roi_for_partially_offscreen_window` 추가.
- 실측: post-fix content `{x:-60,y:23,w:120,h:67,rotation:0,flipped:false}`, ignored E2E **1 passed / 0 failed**(2.87 s, `select_ms=47`, `detected=Some("headshot")`, `elapsed_ms=2092`). 회귀 rot90/flip0/fractional scale 1.25 모두 **1/0**·headshot(`select_ms=52/53/54`, `elapsed_ms=2304/2305/2301`).
- 게이트: `cargo test` **147 passed / 0 failed / 48 ignored**(5.32 s), `cargo build --offline --features custom-protocol` 성공(18.39 s), Node 22 `npm test` **58 passed / 0 failed**(835.5 ms), `npm run build` 성공(1.71 s). 전 단계 pressure io avg10 < 20(기록된 게이트 최대 6.81)·활성 대형 빌드 0, 이 레인 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-offscreen/`(약 188K).
- 한계(정직): 정적으로 왼쪽으로 partially offscreen인 helper 창 1개만 실측했다. 상·하·우 경계 클리핑, 게임 중 창 이동·전체화면 전환 순간의 ROI 재시드, 물리 모니터 회전·hotplug, 1.25 외 fractional scale(1.5는 3.31), XWayland/Xorg 다중 모니터, GNOME/KDE 포털, 실제 PUBG/Proton/BattlEye Wayland는 미검증이다.

## 후속 실측: Wayland 하단 경계 partially offscreen에서 단일 HUD ROI PUBG 이벤트 감지 (2026-12-28 11:16~11:40 KST)
- 대상: `Vision::analyze`가 `FEED_ROI`와 `CENTER_ROI`를 둘 다 매핑할 수 없으면 전체 이벤트 분석을 건너뛰어, 창 하단이 출력 밖으로 나가 CENTER_ROI만 화면 밖이고 FEED_ROI가 보여도 킬피드를 놓치던 경계. 1280×720 `HEADLESS-2`에 480×270 helper를 logical (160,640)에 배치하면 fraction `(0.125,0.8889,0.375,0.375)`·content `{x:40,y:160,w:120,h:68}`이고 FEED_ROI `{120,161,39,19}`는 가시·CENTER_ROI는 `None`. pre-fix ignored E2E **0 passed / 1 failed**(10.53 s, `None` vs `Some("headshot")`).
- 수정: `Vision::feature`가 매핑되지 않은 ROI에 `Features::default()`를 반환하게 하고 `Vision::analyze`의 두 ROI 동시 매핑 조기 반환을 제거했다. 단위 테스트 `vision_analyzes_each_visible_roi_when_other_roi_is_offscreen`로 하단 crop(FEED→Headshot+Kill)과 상단 crop(CENTER→Kill banner)을 검증했다.
- 실측: post-fix `select_ms=47`·`detected=Some("headshot")`·`elapsed_ms=2293`·ignored E2E **1/0**(3.09 s). 회귀 왼쪽 offscreen/rot90/fractional scale 1.25 모두 **1/0**·headshot(`select_ms=46/47/50`, `elapsed_ms=2293/2294/2296`).
- 게이트: `cargo test` **148 passed / 0 failed / 48 ignored**(5.27 s), `cargo build --offline --features custom-protocol` 성공(16.01 s), Node 22 `npm test` **58 passed / 0 failed**(838.7 ms), `npm run build` 성공(1.39 s). pressure io avg10 최대 5.26·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-center-offscreen/`(약 292K).
- 한계(정직): 정적 하단 경계 crop E2E 1건과 상단 crop 단위 테스트만 실측했다. 우측·다중 경계 동시 crop, 게임 중 창 이동·전체화면 전환, 물리 모니터 회전·hotplug, XWayland/Xorg 다중 모니터, GNOME/KDE 포털, 실제 PUBG/Proton/BattlEye Wayland는 미검증이다.

## 후속 실측: Wayland 우측 경계 partially offscreen에서 부분 가시 CENTER_ROI 배너 감지 (2026-12-28 11:46~12:15 KST)
- 대상: `Vision::feature`가 ROI 특징량을 전체 `roi.w × roi.h`로 나누고 `span_x`도 전체 ROI 폭으로 계산해, 창이 출력 오른쪽으로 벗어나 `FEED_ROI`는 완전히 화면 밖이고 `CENTER_ROI`만 부분 가시할 때 배너 픽셀이 화면 밖 면적만큼 희석되던 경계. 1280×720 `HEADLESS-2`에 480×270 helper를 logical (1120,90)에 배치하면 fraction `(0.875,0.125,0.375,0.375)`·content `{x:280,y:23,w:120,h:67}`(창 왼쪽 160 px=33%만 가시)이고 `FEED_ROI`는 `None`, `CENTER_ROI`는 `{309,45,11,20}`이다. pre-fix 신규 단위 테스트 `vision_detects_banner_in_partially_visible_right_edge_roi` **0/1**(`[]`) 및 ignored E2E **0 passed / 1 failed**(10.44 s, `left: None`, `right: Some("kill")`).
- 수정: `Vision::feature`가 프레임 안에서 실제로 샘플한 픽셀 수(`sampled`)로 fg/edge/red/changed를 정규화하고 `span_x`·`bands`의 `row_min`을 가시 열 폭(`visible_w`) 기준으로 계산한다(샘플 0이면 `Features::default()`; 완전 가시·content 없음이면 기존 수치와 동일). 단위 테스트 1개 추가.
- 실측: post-fix ignored E2E **1 passed / 0 failed**(3.08 s, `select_ms=47`, `detected=Some("kill")`, `elapsed_ms=2294`). 우측 50% 가시 창(logical (1040,90)) 배너도 **1/0**·`detected=Some("kill")`(`select_ms=54`, `elapsed_ms=2286`). 회귀는 왼쪽 offscreen·하단 center-offscreen·rot90·fractional scale 1.25 모두 **1/0**·`detected=Some("headshot")`(`select_ms=52/49/49/51`, `elapsed_ms=2300/2302/2296/2303`).
- 게이트: `cargo test` **149 passed / 0 failed / 48 ignored**(5.76 s), `cargo build --offline --features custom-protocol` 성공(21.89 s), Node 22 `npm test` **58 passed / 0 failed**(831.4 ms), `npm run build` 성공(2.18 s). pressure io avg10 최대 14.20·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-right-edge/`(약 252K).
- 한계(정직): sway headless 2출력 합성 helper 창의 우측 경계 두 지점(33%·50% 가시)과 1280×720 단위 프레임만 실측했다. 창이 90% 이상 화면 밖인 경우, 우측+상하 동시 경계 crop, 게임 중 창 이동·전체화면 전환 순간의 ROI 재시드, 물리 모니터 회전·hotplug, XWayland/Xorg 다중 모니터, GNOME/KDE 포털, 실제 PUBG/Proton/BattlEye Wayland는 미검증이다.

## 후속 실측: Wayland 게임 중 창 이동·리사이즈·전체화면 전환 시 PUBG ROI 재시드 (2026-12-28 12:31~13:53 KST)
- 대상: `analyse_stream`이 `content` 변경 시 `vision = Vision::with_content(current)`로 상태를 통째로 교체해, 게임 중 창 이동/전체화면 전환 순간 화면에 남아 있던 같은 킬피드가 새 이벤트로 재감지되던 경계. pre-fix ignored E2E `real_wayland_mid_session_roi_reseed_keeps_event_detection` **0 passed / 1 failed**(7.47 s, `duplicates=["headshot","kill"]`). 1차 수정(1프레임 `changed` 억제)도 실패해 계측으로 확인: 1초 content 폴링이 새 rect를 먼저 알려 캡처가 1프레임 뒤처지고(`frames=11` 구 레이아웃→`frames=12` 신 레이아웃 `changed=0.994`), 새 스케일 `feed_energy-baseline` 0.110으로 정지 피드가 `feed_active=false`에서 새 행으로 오인됐다.
- 수정: `Vision::reseat_warmup`(2프레임)을 두고 `reseat_content`는 content가 실제로 바뀔 때만 무장한다. warm-up 프레임은 감지를 보류하고 그 프레임 특징량으로 `baseline`(feed/center/global_luma)을 새 기하에 맞게 스냅샷·`previous` luma 교체 후, 같은 피드는 `changed≈0`·`energy_diff<0.028`로 재방출되지 않고 새 행은 `changed` 스파이크로 검출된다(`feed_active`/`center_state`/`feed_last_emit` 유지). 단위 테스트 `vision_reseat_keeps_in_flight_state_and_detects_new_events` 추가, `Vision::with_content` 전체 교체 제거.
- 실측(sway 1.10.1 headless 2출력, HEADLESS-2 1280×720, helper 480×270@(160,90), 초기 content `{x:40,y:23,w:120,h:67}`): fullscreen → `{x:0,y:0,w:320,h:180}`·`reseed_ms=41`·`first_detected=Some("headshot")`·`first_ms=2457`·`duplicates=[]`·`next_detected=Some("headshot")`·`restarts=0`·`elapsed_ms=8710` **1/0**(9.55 s); move → `{x:160,y:45,w:120,h:68}`·`reseed_ms=41`·`first_ms=2251`·`duplicates=[]`·next headshot **1/0**(9.42 s); resize → `{x:20,y:11,w:160,h:90}`·`reseed_ms=44`·`first_ms=2258`·`duplicates=[]`·next headshot **1/0**(9.48 s). 회귀 `real_wayland_offset_scaled_window_roi_detects_kill`(scale 1.5, target `1920×1080`) **1/0**(3.15 s, `select_ms=54`, `detected=Some("headshot")`, `elapsed_ms=2299`).
- 게이트: `cargo test` **150 passed / 0 failed / 49 ignored**(5.54 s; 신규 unit 1·ignored E2E 1), `cargo build --offline --features custom-protocol` 성공(30.06 s), Node 22 `npm test` **58 passed / 0 failed**(550.9 ms), `npm run build` 성공(1.59 s). pressure io avg10 최대 17.41·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-roi-reseed/`(약 232K).
- 한계(정직): sway headless 2출력 합성 helper 창 1개로 fullscreen/move/resize 3종만 실측했다. 재시드 2프레임 warm-up 동안(~0.7초) 새 이벤트가 시작되면 놓칠 수 있고, 회전/flipped 출력 중 재시드, 창이 화면 밖과 겹친 상태의 재시드, 1초 content 폴링 지연 단축, 다중 모니터 동시 이동, 물리 모니터 회전·hotplug, XWayland/Xorg, GNOME/KDE 포털, 실제 PUBG/Proton/BattlEye Wayland는 미검증이다.

## 후속 실측: Wayland 회전/flipped 출력에서 게임 중 빠른 PUBG ROI 재시드 (2026-12-28 KST)
- 대상: `9da4bab`의 2프레임 warm-up 뒤에도 `run_wayland_target`이 ROI/content 매핑을 1초 폴링해, 캡처 프레임보다 오래된 ROI로 분석하는 순간이 남았다. flipped-90 출력에서 창을 850 ms 뒤 이동하면 구 ROI가 새 위치 HUD와 겹쳐 같은 이벤트가 재방출됐고, pre-fix ignored E2E `real_wayland_rotated_mid_session_roi_reseed_keeps_event_detection`은 **0 passed / 1 failed**(6.87 s, `duplicates=["headshot","kill"]`)였다.
- 수정: `run_wayland_target`의 출력 소속 확인(`capture.output_matches_pid`)은 1초 주기로 유지하되, ROI/content 매핑 조회(`sway_content_fraction_for_pid`)를 캡처 프레임 직후·파이프 쓰기 전으로 옮겨 매 프레임 갱신한다. sway IPC 일시 실패 시 마지막 매핑을 유지한다. 기존 mid-session E2E는 공통 `run_wayland_mid_session_roi_reseed`/`WaylandReseedCase`로 리팩터링하고, `flipped-90` 초기 orientation `(90,true)`·logical `(220,90)` 이동·`reseed_delay=850ms` 케이스를 추가했다.
- 실측(sway 1.10.1 headless 2출력, `HEADLESS-2` 1280×720, helper 480×270): post-fix 신규 회전/flipped E2E **1 passed / 0 failed**(8.27 s) — `before={x:230,y:20,w:68,h:120,rotation:90,flipped:true}`, `after={x:230,y:5,w:68,h:120,rotation:90,flipped:true}`, `reseed_delay_ms=850`, `reseed_ms=43`, `first_detected=Some("headshot")`, `first_ms=2054`, `duplicates=[]`, `next_detected=Some("headshot")`, `restarts=0`, `elapsed_ms=7467`; 같은 신규 테스트 재실행도 **1/0**. 회귀는 unrotated move/resize **1/0**(9.44/9.70 s, `duplicates=[]`·`restarts=0`)와 static rot90/flipped-90 **1/0**(3.08/3.10 s, `select_ms=46/48`, `detected=Some("headshot")`). 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **150 passed / 0 failed / 50 ignored**(5.93 s; 신규 ignored E2E 1), `cargo build --offline --features custom-protocol` 성공(19.57 s), Node 22 `npm test` **58 passed / 0 failed**(931.9 ms), `npm run build` 성공(Vite 1.72 s). 전 단계 pressure io avg10 < 20(기록된 최대 19.40)·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-transform-reseed/`.
- 한계(정직): sway headless 2출력의 합성 helper 창 1개로 flipped-90 이동 1건과 unrotated·static 회귀만 실측했다. 모든 transform(90/180/270·flipped·flipped-180·flipped-270)의 동적 재시드, 창 밖 경계와 동시 재시드, 3fps ROI 조회에 따른 캡처 지연/FPS 영향, 실제 PUBG/Proton/BattlEye Wayland, 물리 모니터 회전·hotplug, GNOME/KDE 포털은 미검증이다.

## 후속 실측: Wayland 우측+하단 동시 crop 창에서 PUBG death overlay 검출 (2026-12-28 KST)
- 대상: `Vision`의 death `darkened` 판정이 출력 전체 평균 luma를 써서, 창이 우측·하단 경계에서 동시에 잘리면 창 밖 데스크톱 픽셀이 death darkening을 희석해 `Death`를 `Kill`로 오분류하던 경계. 480×270 helper 창을 logical (1040,560)에 둔 1280×720 출력(content `{x:260,y:140,w:120,h:67}`)에서 pre-fix ignored E2E `real_wayland_cropped_window_death_overlay_is_detected` **0 passed / 1 failed**(10.58 s, `events=["kill"]`).
- 수정: `ContentMap::local_point`/`covers_output_point` 역매핑을 추가하고 `Vision::visible_luma`로 창 content가 덮는 canonical 표본만 평균 내 death darkening을 판정한다. `content`가 없는 X11/전체 프레임 경로는 기존 전체 평균을 유지한다. 단위 테스트 `content_local_point_inverts_all_orientations`, `vision_detects_death_overlay_in_right_bottom_cropped_window`와 ignored E2E를 추가했다.
- 실측(sway 1.10.1 headless 2출력, `HEADLESS-2` 1280×720, helper 480×270 death mode): post-fix E2E **1 passed / 0 failed** — `fraction=((0.8125,0.7777777777777778,0.375,0.375),0,false)`, `select_ms=48`→최종 재실행 `46`, `detected=Some("death")`, `events=["death"]`, `elapsed_ms=2093`→`2291`. 회귀는 우측+하단 banner(1/0, kill, `select_ms=51`), 좌측+하단90 feed(1/0, headshot, `select_ms=52`), 우측+상단 banner(1/0, kill, `select_ms=48`), scale 1.25·rot90·offscreen(각 1/0, headshot, `select_ms=50/48/47`)와 flipped-90 mid-session move reseed(1/0, `reseed_ms=41`, `duplicates=[]`, `restarts=0`, `elapsed_ms=7655`).
- 게이트: `cargo test` **152 passed / 0 failed / 51 ignored**(5.55 s; 신규 unit 2·ignored E2E 1), `cargo build --offline --features custom-protocol` 성공(19.21 s), Node 22 `npm test` **58 passed / 0 failed**(1.04 s), `npm run build` 성공(Vite 2.20 s). 전 단계 pressure io avg10 < 20(기록된 최대 14.35)·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-edge-crop/`(약 1.2 MB).
- 한계(정직): sway headless 2출력의 합성 helper 창 1개로 normal transform의 우측+하단 동시 crop death overlay 1건과 경계·transform 회귀만 실측했다. 회전/flipped 출력과 우측+상하 동시 crop의 결합, 90% 이상 오프스크린 창, 다중 crop 동시성, 물리 모니터 회전·hotplug, XWayland/Xorg 다중 모니터, GNOME/KDE 포털, 실제 PUBG/Proton/BattlEye Wayland는 미검증이다.

## 후속 실측: Wayland 우측+상하 동시 crop 창에서 PUBG death overlay 검출 (2026-12-28 KST)
- 대상: 창이 우측·상·하 경계에서 동시에 잘려 `CENTER_ROI`에 death 배너의 좁은 red 조각만 남는 경계. 1600×900 helper 창 logical (700,-45), `HEADLESS-2` 1280×720(content `{x:175,y:-11,w:400,h:225}`, fraction `((0.546875,-0.0625,1.25,1.25),0,false)`)에서 death overlay가 기존 full-ROI `fg>=0.012`·`edge>=0.010` 하한을 충족하지 못해 pre-fix ignored E2E `real_wayland_cropped_window_death_overlay_is_detected` **0 passed / 1 failed**(10.43 s, `events=[]`)였다.
- 수정: `Features.coverage`(ROI 가시 샘플 비율)를 추가하고, `coverage < 0.98`인 clipped `CENTER_ROI`에서만 death_visual의 fg/edge 하한을 0.003/0.004로 낮춘다. 완전 가시·X11 경로는 기존 0.012/0.010을 유지한다. 단위 테스트 `vision_detects_death_overlay_in_right_top_bottom_cropped_window` 추가.
- 실측(HEAD, sway 1.10.1 headless 2출력): post-fix E2E **1 passed / 0 failed**(3.15 s) — `select_ms=56`, `detected=Some("death")`, `events=["death"]`, `elapsed_ms=2505`. 회귀는 우측+상하 banner kill(1/0, 3.10 s), 우측+하단 death(1/0, 3.09 s), flipped-90 feed headshot(1/0, 3.10 s), 좌측+하단90 feed headshot(1/0, 3.10 s). 이미지 열람 없이 수치만 사용했다.
- 게이트: `cargo test` **154 passed / 0 failed / 51 ignored**(5.45 s), `cargo build --offline --features custom-protocol` 성공(24.62 s), Node 22.16.0 `npm test` **58 passed / 0 failed**(1006.2 ms), `npm run build` 성공(Vite 2.11 s). 전 단계 pressure io avg10 최대 19.37(<20)·활성 대형 빌드 0, 잔류 sway/helper/ffmpeg 0. `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`.
- 증거: `/mnt/ssd120/evidence/fullmoon-pubg/wayland-triple-crop/{run-pre4,run-post5,run-reg5-*,head-*.log,gate.sh,start_sway.sh,run_case.sh,helper/}`(약 1.3 MB) 및 `/mnt/ssd120/evidence/fullmoon-pubg/right-top-bottom-death-crop/{gate.txt,cargo-test.log}` (레포 밖).
- 한계(정직): sway headless 2출력의 합성 helper 창 1개로 normal transform의 우측+상하 동시 crop 1건과 경계·transform 회귀만 실측했다. 회전/flipped 출력과 우측+상하 동시 crop의 결합, 90% 이상 오프스크린, 다중 crop 동시성, XWayland/Xorg 다중 모니터, 물리 모니터 회전·hotplug, GNOME/KDE 포털, 실제 PUBG/Proton/BattlEye Wayland는 미검증이다.

## 경계 후보 기록: 회전/flipped 창에서 `CENTER_ROI` span/bands가 출력 방향으로 계산됨 (2026-12-29 KST, 수정 전)
- 수정 지점(파일·줄, HEAD 30c4771 기준): `launcher/src-tauri/src/pubg_events.rs` `Vision::feature` — 437-439행 주석은 mask가 "window's upright canonical orientation"이라고 적지만, 실제로는 441-479행이 `map_roi(ROI, content)` 출력 bbox의 `yy*roi.w+xx`로 `mask[idx] = f`를 기록한다. 이어 502·529-533행 `visible_w`/`span_x`와 436·510-522행 `rows`/`bands`도 출력 x/y 기준이다. 90/270° 회전 창에서는 배너 텍스트 긴 축이 출력 y로 돌아가 `span_x`가 텍스트 길이가 아닌 높이 비율(≈7/54)이 되어 646·665·671행 `center.span_x` 게이트(0.20/0.42/0.24)를 못 넘을 수 있다. 현재는 코드 확인만 했고 실패 단위 테스트로 재현하지 않았다.
- 기존 테스트 유무: 회전/flipped는 `vision_maps_feed_roi_into_rotated_window_content`(2243행), `vision_maps_feed_roi_into_flipped_window_content`(2322행)의 killfeed와 `vision_detects_death_overlay_in_flipped_cropped_window`(2618행)의 death만 있다. 회전/flipped content의 CENTER banner(Kill/Knock/Chicken) 테스트는 없다 — 2493·2557행 banner 테스트는 모두 rotation 0·flipped=false이고 `content_local_point_inverts_all_orientations`(2164행)는 역변환만 확인한다.
- 참고(실측): 00:01 KST 임시 probe로 rotation 0/90/180/270 × flipped × crop 288조합의 death를 돌려 misses=0이었고, probe는 커밋 전 제거해 워크스페이스는 docs 외 clean이다. 다음 단계는 회전 banner 실패 단위 테스트 추가 뒤 canonical 방향 span/bands 계산으로 수정이다.

## 정정: d89d97b "회전 창 CENTER_ROI span/bands 출력 방향" 기록 철회 (2026-12-29 KST)
- 확인: `Vision::feature` 414-482행은 `map_roi` 출력 bbox가 아니라 canonical HUD ROI 상수(`FEED_ROI`/`CENTER_ROI`, `analyze` 호출부 558-563행)를 순회한다. 442-482행에서 각 `(roi.x+xx, roi.y+yy)`를 `ContentMap::point`로 캡처 프레임에 매핑해 샘플하고 `mask/rows/min_x/max_x`도 canonical index(480행 `yy*roi.w+xx`)로 기록하며 `visible_w`(504행)·`span_x`(531-535행)도 canonical 기준이므로, `span_x`/`bands`/`edges`는 이미 90/180/270·flipped에서 upright canonical 축이다. d89d97b의 "출력 bbox 기준" 서술은 오독이었다.
- 실측(HEAD d89d97b, 임시 단위 probe 2종 후 제거): 90/270·flipped measured content 6종 × Kill/Knock/Chicken 3종 = 18조합 모두 해당 이벤트 검출(누락 0). rotation×flip×crop 260조합 banner에서 banner fg 50% 이상 가시인 경우 누락 0건. rot90 `{230,40,68,120}` Kill은 fg=0.0301·red=0.0301·edge=0.0466·span_x=0.5549·bands=1로 canonical 값(텍스트 96/164)과 일치했고, rot0 동일 배너와도 동일했다.
- 대응: 회전/flipped CENTER banner 단위 테스트가 없었으므로 `vision_detects_center_banners_in_rotated_window_content`(Kill/Knock/ChickenDinner × 6 rotation/flip rect)를 추가하고 `feature` 주석을 canonical 순회가 드러나게 정정했다. 결함이 재현되지 않아 로직 변경은 없다.
- 남은 경계(정직): 480×270 helper(scale 0.375)에서 1px 글리프가 `fill_scaled` 반올림으로 9~37px만 그려지는 합성 픽스처 aliasing은 관측됐으나 회전과 무관하게 unrotated에서도 동일해 별도 경계로 남긴다. 실제 PUBG/Proton/BattlEye Wayland, 물리 회전·hotplug는 여전히 미검증이다.

## 후속 수정: Wayland content 매핑에서 유지 중인 death overlay가 다음 프레임에 Kill 배너로 재분류 (2026-12-29 KST)
- 대상: `Vision::analyze` center 분기의 `death_visual`은 `changed > 0.055`라 전이 프레임에서만 참이어서 Death는 첫 프레임에만 나오는데, 다음 정지 프레임에서도 `center_present && center.red > 0.0025 && center.span_x >= 0.24`(red Kill 배너 게이트)가 참으로 남아 같은 "YOU DIED" 오버레이가 Kill로 재방출됐다. X11 전체 프레임 경로(`Vision::new()`)는 center_present가 서지 않아 드러나지 않고 content 매핑 경로에서만 `[Death, Kill]`이 나왔다(pre-fix 신규 단위 테스트 `vision_death_overlay_does_not_emit_kill_banner_on_held_frames` **0 passed / 1 failed**: `[Death, Kill]`, probe E1 `fg=0.0714 red=0.0714 edge=0.1028 span=0.5854 chg=0.0000 cur_luma=1.22 base=22.35`).
- 수정: `center_kind`의 red Kill 배너 분기에 `&& !darkened`를 추가해 프레임이 아직 어둡게 읽히는 동안은 빨간 중앙 텍스트를 Kill 배너로 보지 않는다. `death_visual`(Death)과 gold/white(Chicken/Knock) 경로는 유지했다.
- 검증: `cargo test --offline -j 2 --bin fullmoon pubg_events::tests:: -- --test-threads=1` **18 passed / 0 failed / 19 ignored**(8.62 s), 전체 단위 테스트 바이너리 **156 passed / 0 failed / 51 ignored**(9.55 s). 게이트 io some avg10 3.37·MemAvailable 7.4 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/death-held-kill/`.
- 한계(정직): 합성 320x180 fixture 3종(전체·축소·rot90 우측+상하 crop)의 정지 death 프레임만 단위 검증했다. 실제 PUBG/Proton/BattlEye Wayland, 실제 "YOU DIED" 배너의 다른 배색·애니메이션, death 중 다른 red HUD 요소 동시 표시, 물리 회전·hotplug, GNOME/KDE 포털은 미검증이다.

## 후속 수정: 장시간 유지된 death overlay에서 luma 기준선 적응으로 `darkened`가 꺼져 Kill 재분류 (2026-12-29 KST)
- 대상: `Vision::analyze`의 moving background 모델이 `!death_visual`일 때 `baseline.global_luma`를 0.97/0.03으로 계속 갱신해, 유지 중인 death overlay 정지 프레임에서 기준선이 어두운 값으로 내려갔다. 320x180 content fixture 12프레임째 `cur=1.22 base=16.33`로 `global_delta=-15.1 > -16`이 되어 `darkened`가 꺼지고 71a9f52의 `!darkened` 게이트를 뚫어 같은 "YOU DIED" red 텍스트가 Kill로 재방출됐다(pre-fix 신규 테스트 `vision_long_held_death_overlay_stays_death_and_never_kills` **0 passed / 1 failed**: `[Death, Kill]`, probe L12 `det=["Kill"]`).
- 수정: `baseline.global_luma` 갱신을 `!death_visual && !center_present`로 제한해 중앙 배너(유지 중 death overlay 포함)가 화면에 있는 동안 기준선이 어두운 프레임으로 끌려가지 않게 했다. 배너가 사라지면 기존 0.97/0.03 적응이 그대로 재개된다.
- 검증: `cargo test --offline -j 2 --bin fullmoon pubg_events::tests:: -- --test-threads=1` **19 passed / 0 failed / 19 ignored**(9.25 s), 전체 단위 테스트 바이너리 **157 passed / 0 failed / 51 ignored**(9.83 s). 게이트 io some avg10 6.41·MemAvailable 9.1 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/death-baseline-drift/`.
- 한계(정직): 합성 320x180 content fixture의 30프레임 정지 death만 단위 검증했다. 중앙 배너가 수 초간 떠 있는 실제 PUBG UI에서 기준선 고정 부작용, 실제 PUBG/Proton/BattlEye Wayland, 물리 회전·hotplug, GNOME/KDE 포털은 미검증이다.

## 후속 수정: clip 구간에 이벤트가 50개를 넘으면 마커가 가장 오래된 50개만 유지 (2026-12-29 KST)
- 대상: `Tracker::markers`가 `events`(오래된 순)를 앞에서부터 `.take(50)`해, 한 클립 구간에 50개를 넘는 이벤트가 있으면 클립 끝에 가장 가까운 최신 이벤트가 잘렸다. 1초 간격 60이벤트·`duration=120`에서 pre-fix 신규 테스트 `tracker_markers_keep_the_newest_events_when_the_cap_is_hit` **0 passed / 1 failed**: `offset_s`가 `60..109`만 반환(최신 119 누락).
- 수정: `markers`가 `self.events.iter().rev()`로 최신부터 50개를 고른 뒤 `offset_s` 오름차순으로 정렬한다. `events` deque가 최신 100개를 유지하는 방향과도 일치한다.
- 검증: `cargo test --offline -j 2 --bin fullmoon pubg_events::tests:: -- --test-threads=1` **20 passed / 0 failed / 19 ignored**(9.15 s), 전체 단위 테스트 바이너리 **158 passed / 0 failed / 51 ignored**(9.82 s). 게이트 io some avg10 6.95·MemAvailable 9.1 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/marker-cap-newest/`.
- 한계(정직): 합성 Tracker 이벤트 60개(1초 간격)·duration 120 단일 케이스만 단위 검증했다. 실제 PUBG 경기에서 50개 초과 이벤트가 한 클립 구간에 몰리는 빈도, 클립 UI의 50개 마커 표시, 실제 PUBG/Proton/BattlEye는 미검증이다.

## 후속 수정: `wss://` 스킴만 있는 OBS 주소가 유효로 통과 (2026-12-29 KST)
- 대상: `clips::valid_obs_url`이 `(ws:// || wss://) && url.len() > 5`라 5바이트 `"ws://"`는 거부하지만 6바이트 `"wss://"`(host 없음)는 통과했고 `apply_patch`가 그대로 저장했다. pre-fix 신규 테스트 `scheme_only_obs_urls_are_refused` **0 passed / 1 failed**: `"wss://" must be refused`, `"  wss://  "`(trim 후 동일)도 통과.
- 수정: `strip_prefix("wss://").or_else(|| strip_prefix("ws://"))`로 스킴을 떼어낸 뒤 host가 비어 있지 않은지 검사한다.
- 검증: `cargo test --offline -j 2 --bin fullmoon -- --test-threads=1` **159 passed / 0 failed / 51 ignored**(9.52 s). 게이트 io some avg10=9.28·MemAvailable 8.5 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/obs-url-scheme/`.
- 한계(정직): `valid_obs_url`/`apply_patch` 단위 경계만 검증했고 실제 OBS WebSocket 서버 연결, host 형식 오류(포트 범위·경로), UI 저장 흐름은 미검증이다.

## 후속 수정: `write_packed_async`가 행 폭보다 작은 stride에서 슬라이스 패닉 (2026-12-29 KST)
- 대상: `wayland_capture::write_packed_async`가 `data.len() < info.bytes()`는 `UnexpectedEof`로 거부했지만 `stride < row`(width*4)는 검사하지 않아 마지막 행 `data[start..start+row]`가 버퍼를 넘어 패닉했다. `capture()`(943행)는 자체 검사하지만 `FrameInfo`는 pub이고 `xreplay`/`pubg_events`가 이 함수를 직접 호출한다. pre-fix 신규 테스트 `packed_writer_rejects_a_stride_smaller_than_one_row` **0 passed / 1 failed**: `range end index 24 out of range for slice of length 16`.
- 수정: `stride < row`이면 `InvalidData`("Wayland frame stride is smaller than one row")로 거부한다.
- 검증: `cargo test --offline -j 2 --bin fullmoon -- --test-threads=1` **160 passed / 0 failed / 51 ignored**(9.72 s). 게이트 io some avg10=6.42·MemAvailable 8.4 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/wayland-short-stride/`.
- 한계(정직): 합성 `FrameInfo` 1건만 단위 검증했다. 실제 wlroots가 `stride < width*4`를 보내는 경우(스펙 위반), 스트림 재기동 시 동작, 실제 PUBG/Proton/BattlEye Wayland는 미검증이다.

## 후속 수정: 빈 인스턴스 id가 `instances` 루트 디렉터리로 해석 (2026-12-29 KST)
- 대상: `paths::sanitize("")`가 빈 문자열을 그대로 반환해 `instance_dir("")` == `<root>/instances`가 됐다. `commands::instance_delete`는 인덱스에서 id가 일치하는 항목을 지운 뒤 `remove_dir_all(paths::instance_dir(&id))`를 호출하므로, 빈 id 인스턴스가 있으면 모든 인스턴스 폴더를 지울 수 있었다(`clips::sanitize_id`는 빈 id를 "clip"으로 대체하는데 `paths::sanitize`만 비어 있었다). pre-fix 신규 테스트 `empty_instance_id_never_resolves_to_the_instances_root` **0 passed / 1 failed**: `empty id must not sanitize to nothing`.
- 수정: 정제 결과가 비면 `"instance"`로 대체해 항상 `instances` 아래 자식 폴더가 되게 했다(`..` → `__`, `a/b` → `a_b`는 기존과 동일).
- 검증: `cargo test --offline -j 2 --bin fullmoon -- --test-threads=1` **161 passed / 0 failed / 51 ignored**(9.52 s). 게이트 io some avg10=0.59·MemAvailable 9.0 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/paths-empty-id/`.
- 한계(정직): `paths::sanitize`/`instance_dir` 단위 경계만 검증했다. UI에서 빈 id 인스턴스가 실제 생성되는 경로, `instance_delete` Tauri 커맨드 통합 실행, 기존 인스턴스의 id 마이그레이션은 미검증이다.

## 후속 수정: OS+features를 함께 가진 규칙이 features 게이트를 무시 (2026-12-29 KST)
- 대상: `version::allowed`의 매치가 `(Some(os), _)`로 features를 무시해, `{"os":{"name":"linux"},"features":{"has_custom_resolution":true}}` 같은 규칙이 OS만 맞으면 allow로 평가됐다. 문서 주석("Feature-gated args ... are declined")과 `(None, Some(_)) => false` 처리와 모순이다. pre-fix 신규 테스트 `os_scoped_feature_rules_are_declined_too` **0 passed / 1 failed**: `assertion failed: !allowed(&Some(vec![r]))`.
- 수정: 매치 순서를 `(_, Some(_)) => false`를 먼저 두어 OS가 함께 있어도 모든 features 게이트 규칙을 거절한다. OS-only allow/disallow 규칙은 그대로다.
- 검증: `cargo test --offline -j 2 --bin fullmoon -- --test-threads=1` **162 passed / 0 failed / 51 ignored**(9.59 s). 게이트 io some avg10=4.65·MemAvailable 8.8 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/feature-rule-os-arm/`.
- 한계(정직): 합성 `Rule` 2건만 단위 검증했다. 실제 Mojang/Fabric manifest에 OS+features 결합 규칙이 존재하는지, 실행 인자 조립 전체, 게임 실행은 미검증이다.

## 후속 수정: classpath 중복 제거가 인접 항목만 지워 비인접 중복이 남음 (2026-12-29 KST)
- 대상: `launch::classpath`가 `entries.dedup()`를 써서 `Vec::dedup`의 "연속 중복만 제거" 동작상, `VersionJson::inherit`처럼 자식 overlay가 부모 라이브러리를 다른 항목 사이에 다시 나열하면 같은 jar 경로가 classpath에 두 번 들어갔다. pre-fix 신규 테스트 `classpath_drops_duplicate_library_paths_even_when_not_adjacent` **0 passed / 1 failed**: `left: 4, right: 3`.
- 수정: `HashSet`으로 첫 등장만 유지하며 걸러낸다(자식 라이브러리가 부모보다 앞선 순서 보존). 클라이언트 jar 추가와 구분자 처리는 그대로다.
- 검증: `cargo test --offline -j 2 --bin fullmoon -- --test-threads=1` **163 passed / 0 failed / 51 ignored**(9.80 s). 게이트 io some avg10=3.71·MemAvailable 8.2 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/classpath-nonadjacent-dup/`.
- 한계(정직): 합성 `VersionJson` 라이브러리 3개만 단위 검증했다. 실제 Mojang/Fabric manifest에서 같은 라이브러리가 중복되는 빈도, JVM 실행과 클래스패스 로딩 순서, 실제 게임 실행은 미검증이다.

## 후속 수정: 기존 권한 넓은 임시 파일이 비밀 OBS 설정 권한을 이어받음 (2026-12-29 KST)
- 대상: `obs_runtime::write_private_json`은 `runtime.json.tmp`를 `OpenOptions::mode(0o600)`로 열지만 Unix에서 `mode`는 새 파일 생성 시에만 적용된다. 이전 크래시로 `0644`인 `.json.tmp`가 남아 있으면 truncate 후 비밀 OBS websocket 설정(`runtime.json`)으로 rename되어 권한이 계속 `0644`가 된다. pre-fix 신규 테스트 `private_json_repairs_a_preexisting_world_readable_temp_file` **0 passed / 1 failed**: `runtime.json must be private` (`left: 420`, `right: 384`, 즉 `0644` vs `0600`).
- 수정: 연 파일 핸들에 Unix에서 쓰기 전에 `set_permissions(0o600)`을 명시 적용해 기존 tmp의 넓은 권한을 좁힌 뒤 내용을 기록·rename한다. 새 파일 생성 시 `mode(0o600)`은 그대로 유지한다.
- 검증: `cargo test --offline -j 2 --manifest-path launcher/src-tauri/Cargo.toml --bin fullmoon -- --test-threads=1` **164 passed / 0 failed / 51 ignored**(9.47 s). 게이트 io some avg10=4.90·MemAvailable 9.0 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/obs-tmp-perms/`.
- 한계(정직): 합성 `0644` tmp 1건만 단위 검증했다. 실제 크래시 재기동, Windows ACL, symlink/디렉터리 경쟁, 실제 OBS 실행은 미검증이다.

## 후속 수정: asset index의 짧거나 비정상 해시가 설치 중 패닉·경로 이탈 유발 (2026-12-29 KST)
- 대상: `install::asset_items`가 검증 없이 `&o.hash[..2]`를 슬라이스해, 2바이트 미만이거나 UTF-8 경계가 아닌 해시에서 패닉이 났고, hex가 아닌 `../` 포함 해시는 `assets/objects` 밖 경로를 만들 수 있었다. pre-fix 신규 테스트 `asset_index_rejects_a_hash_that_is_not_40_lower_hex` **0 passed / 1 failed**: `end byte index 2 is out of bounds for string of length 1`.
- 수정: `asset_items_from_index`로 순수 조립부를 분리하고, 각 객체 해시가 정확히 40자의 소문자 ASCII hex인지 슬라이스 전에 검증해 아니면 `Error::Invalid`로 거부한다.
- 검증: `cargo test --offline -j 2 --manifest-path launcher/src-tauri/Cargo.toml --bin fullmoon -- --test-threads=1` **165 passed / 0 failed / 51 ignored**(9.83 s). 게이트 io some avg10=11.40·MemAvailable 8.4 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/asset-hash/`.
- 한계(정직): 합성 `AssetIndex`의 비정상 해시 4건과 정상 해시 1건만 단위 검증했다. 실제 Mojang/Fabric asset index 다운로드·설치 전체, UI 설치 경로는 미검증이다.

## 후속 수정: Microsoft 세션 토큰 파일이 기본 umask 권한으로 저장됨 (2026-12-29 KST)
- 대상: `auth::put_session`/`forget_session`이 access/refresh token을 담는 `sessions.json`을 범용 `store::write`로 저장해, 새 파일이 기본 umask 권한(환경 `0664`)으로 생성됐다. pre-fix 신규 테스트 `stored_sessions_are_private_to_the_user` **0 passed / 1 failed**: `left: 436` vs `right: 384`.
- 수정: `store::write_private`를 추가해 Unix에서 tmp를 `mode(0o600)`으로 열고 연 핸들에도 `set_permissions(0o600)`을 적용한 뒤 atomic rename한다. `auth`의 세션 쓰기 두 경로를 이 함수로 교체했다.
- 검증: `cargo test --offline -j 2 --manifest-path launcher/src-tauri/Cargo.toml --bin fullmoon -- --test-threads=1` **166 passed / 0 failed / 51 ignored**(10.68 s). 게이트 io some avg10=13.75·MemAvailable 7.7 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`. 증거 `/mnt/ssd120/evidence/fullmoon-pubg/auth-session-perms/`.
- 한계(정직): 합성 세션 1건의 쓰기 권한만 단위 검증했다. 기존 `0644` `sessions.json`의 소급 chmod, Windows ACL, 실제 Microsoft 로그인·토큰 갱신 E2E는 미검증이다.
## 후속 수정: 동시 다운로드가 같은 .part 임시 파일을 공유 (2026-12-29 KST)
- 대상/수정: `download::fetch_one`이 `item.path.with_extension("part")`를 써서 동일 target(중복 asset hash·라이브러리) 동시 다운로드가 같은 임시 파일을 truncate/rename했다. target별 `pid+uuid` `.part` 경로로 분리하고 실패 시 guard로 정리한다.
- 검증/한계: `cargo test --offline -j 2 --manifest-path launcher/src-tauri/Cargo.toml --bin fullmoon -- --test-threads=1` **167 passed / 0 failed / 51 ignored**(9.56 s), 게이트 io avg10=7.19·MemAvailable 5.4 GiB, 증거 `/mnt/ssd120/evidence/fullmoon-pubg/download-part-unique/`. 합성 target 경로 1건으로 `.part` 분리만 단위 검증했고 실제 중복 asset hash 동시 다운로드·설치 E2E는 미검증이다.
## 후속 수정: 라이브러리 manifest 경로가 libraries 디렉터리 밖으로 이탈 가능 (2026-12-29 KST)
- 대상/수정: `version::Library::rel_path`가 manifest의 `downloads.artifact.path`/좌표 유래 경로를 검증 없이 반환해 `shared/libraries` 밖 쓰기·classpath 주입이 가능했다. 비어 있지 않고 backslash·absolute·parent/root 컴포넌트가 없는 Normal 경로만 허용하는 `safe_library_path`를 추가했다.
- 검증/한계: `cargo test --offline -j 2 --manifest-path launcher/src-tauri/Cargo.toml --bin fullmoon -- --test-threads=1` **168 passed / 0 failed / 51 ignored**(9.58 s), 게이트 io avg10=11.27·MemAvailable 7.9 GiB, 증거 `/mnt/ssd120/evidence/fullmoon-pubg/library-path-containment/`. 합성 Library 경로 6건만 단위 검증했고 실제 악성 manifest 설치·JVM classpath 실행은 미검증이다.
## 후속 수정: clips index.json의 클립 경로가 clips 폴더 밖을 가리켜도 로드·유지됨 (2026-12-29 KST)
- 대상/수정: `clips::load_index_from`이 저장된 각 `clip.path`의 존재만 `try_exists`로 확인해, 변조된 index.json의 clips 폴더 밖 파일(존재하는 경우)도 목록에 노출되고 pruned index에 다시 기록됐다. 이제 `contained(dir, Path::new(&clip.path))`로 canonical containment(심링크 해소 포함)를 확인해 밖으로 이탈한 행을 drop하고 index를 다시 쓴다.
- 검증/한계: pre-fix 신규 테스트 `an_index_pointing_outside_the_clip_folder_is_dropped` **0 passed / 1 failed**(left `["escape", "kept"]` vs right `["kept"]`, evidence `prefix-fail.log`), 수정 후 `cargo test --offline -j 2 --manifest-path launcher/src-tauri/Cargo.toml --bin fullmoon -- --test-threads=1` **169 passed / 0 failed / 51 ignored**(9.70 s), 게이트 io some avg10=26.55·MemAvailable 7.7 GiB, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-pubg/cargo-target`, 증거 `/mnt/ssd120/evidence/fullmoon-pubg/clips-index-containment/`. 합성 index.json 1건만 단위 검증했고 실제 변조 index.json·UI 클립 목록 렌더링·thumbnail/editor E2E는 미검증이다.
