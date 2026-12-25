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

## 마일스톤 체크리스트
- [ ] M1. 제로 세팅 & Invisible 녹화 엔진 (portable OBS 자동 프로비저닝·격리·자동 복구·게임 실행/종료 연동·에러 UX)
- [ ] M2. 게임 성능 영향 극단적 최소화 (GPU 인코더 자동 탐색 NVENC/AMF/QSV/VideoToolbox/VA-API→x264 폴백, RAM 리플레이 버퍼, 게임 활성 시 백그라운드 인코딩 유예/스레드 제한·우선순위 하향)
- [ ] M3. 마인크래프트 이벤트 감지 & 자동/수동 클립 제작 (i3/mod Fabric 이벤트 브리지: PvP 킬/클러치, 보스 처치, 카지노/희귀 드랍, 도전과제, 사망/하이라이트 + 쿨다운/중복 방지 + 클럭 스큐 안전 타임라인 마커 + 포스트롤 저장 + 인게임 토스트/단축키)
- [ ] M4. 고효율 압축 & 인앱 트리밍/편집 (구간 트리밍, 타임라인 이벤트 마커, 썸네일 생성, H.264/HEVC/AV1 스마트 프리셋, 디스코드 8/10/25MB & 클립 SNS 용량 자동 맞춤 2-pass/적응 비트레이트, `+faststart`, 업로드 확정 전 마스터 보존)
- [x] M5. 디스코드 & 클립 SNS 연동 (원클릭 계정/토큰 연결, 재시도 가능한 업로드 큐·진행률 UI, `game: "minecraft"` 메타/이벤트 전송, 디스코드 공유/링크 복사, 연동 계약 `/mnt/ssd120/lane-fullmoon-clips-sns`와 정합)
- [ ] M6. 대형 상장사급 UI/UX 마감 & 실측 검증 (cargo test, npm test, npm run build, headless Chromium 전 화면 시각 검증 스크린샷, FFmpeg 실제 인코딩/용량/화질 실측, mock+실제 파이프라인 E2E 테스트)

## 검증 기록 (증거는 위 외부 디렉터리)
- M1 f705ab1 · Windows x64 ZIP SHA-256 고정, 게임 연동, 격리 프로필·재시작, 한국어/영어 UX. m1-cargo 90 통과/2 명시적 제외, npm 45/45, Vite 2.63초. Debian 30.2.3 Xvfb 창 테스트: 실제 저장 7.402667초 / 4,573,321 B, **검은 화면**으로 프레임 검증 실패. Windows 트레이/설치·macOS 미검증. Linux와 macOS는 기존 설치 사용.
- M2 143de68 · m2-cargo 91 통과/2 제외, npm 45/45, Vite 7.65초. FFmpeg 5개 하드웨어 프로브 모두 불가 → obs_x264, 2 threads/720p30 실제 로그 확인. Minecraft 26.1.2 llvmpipe에서도 7.3초 파일은 검은 영상. GPU 및 플레이 FPS 미측정.
- M2 보완 f320e82 · m2-x11.log: 실제 Minecraft 26.1.2 시작 화면, X11 창 PID 지정 → RAM → 무재인코딩 MP4 → 썸네일. 7.000초/1,386,113 B, clip-94d474…jpg 육안 확인. Linux CPU 경로는 무음, Wayland 미지원.
- M3 2d45759 · Gradle test jar 247건/24초, 번들 교체. cargo 92 통과/2 제외(중복·쿨다운·마커 포함), npm 45/45, Vite 4.24초. 사망/회복·번역 이벤트와 승인된 서버 notice ID 기반. 실제 PvP·서버 notice 매핑과 토스트 왕복은 미검증.
- M4 019faa5 · cargo 93 통과/3 제외, npm 45/45, Vite 4.22초. m4-real: Minecraft 30초/5,838,913 B. m4-trim: 실제 6초 H.264 4개 상한 모두 통과, 원본 byte equality 확인. m4-full: 29초 8/10 MB 2-pass 결과 각각 1,205,546 / 1,205,538 B. 게임 시작 화면 소재이며 격전 장면 아님.
- M4 화질 추가: m4-ssim.log · 29초 25 MB 상한(509,764 B)과 같은 구간 원본 비교 SSIM All 0.997432. 시작 화면 한정.
- M5 `feat(clips): queue ...` · m5-cargo 96 통과/4 제외, npm 47/47, Vite 1.39초. m5-post.log + m5-contract.log: 실제 Minecraft 원본 복사본과 테스트 마커, 1~4초 선택 → 매 시도 재인코딩 → 로컬 HTTP → SNS v2 clipsCore.ts validateMeta/sniffVideo/sniffImage. 401→413→503→201 총 10.74초, 각 MP4 100,676 B + JPEG 23,126 B, offsetS 2→1, 원본 매회 byte equality. UI 큐는 명시적 재시도(413 시 상한 축소), 재시작 시 자동 재게시 금지. OS 보안 저장소·실서비스 인증/게시 및 Discord 실전송은 테스트 대상 아님. Discord 버튼은 복사 후 채팅을 열며 전송은 사용자 선택.
