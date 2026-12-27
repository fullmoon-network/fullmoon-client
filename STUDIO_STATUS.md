# Fullmoon Clip Studio (E1~E4) — 상태 · 실측 보고서

- 워크트리: `/mnt/ssd120/lane-fullmoon-studio` (symlink `/home/person/lane-workspaces/fullmoon-studio`)
- 브랜치: `feat/clips-studio` (base: `e8a6996`)
- 증거(레포 밖): `/mnt/ssd120/evidence/fullmoon-studio/`
- 빌드/스크래치(레포 밖): `CARGO_TARGET_DIR=/mnt/ssd240/build/cargo-target/fullmoon-studio`(직전 워밍 캐시를 시드해 전체 `cargo test` 실행), `FULLMOON_STUDIO_SCRATCH=/mnt/ssd120/build/fullmoon-studio/test-tmp`
- 최종 실측: 2026-12-27 05:53~2026-12-28 00:12 KST (Linux, FFmpeg 7.1.5, Node v22.16.0, Chrome headless shell 159.0.8154.112 / Playwright Chromium 1243, Intel Haswell iGPU VA-API)

## 요구사항 체크리스트 (모두 실측 통과 항목만 체크)

- [x] **E1 트랙/프로젝트/히스토리** — 5종 트랙(video·overlay·text·sticker·audio) 무제한 추가/삭제/재정렬/잠금/뮤트/솔로, 비파괴 JSON 저장·복원(정규화 포함), bounded Undo/Redo(미래 스택 초기화) — 계약 테스트 3개 통과
- [x] **E2 저사양 프리미티브** — LRU 캐시 상한, 프레임 캐시 키(preview scale)·inflight dedupe, 피크 캐시 상한, 480→720 프록시 비용 사다리, 트랙/클립 가상화, 프레임 미터, **React 상태 밖 60Hz 트랜스포트 클럭**, 불투명 프리뷰 레이어 오클루전 컬링 — 계약 테스트 5개 통과
- [x] **E3 Vegas식 조작 + 범용 효과** — `S` 분할(양쪽 비파괴, sourceStart 보존), 자기 스냅, 리플 삭제, 자동 크로스페이드, 마커, 키프레임 easing(linear/ease-in-out/끝점 유지), 원클릭 효과(속도 0.25~4×·프리즈·PiP·크로마키·블렌드·블러·컬러·오디오 노멀라이즈/더킹), mute/solo 필터와 플레이헤드 로컬 디코드 윈도우 — 계약 테스트 5개 통과
- [x] **프리뷰 contain/cover 프레임 맞춤** — 실제 320×320 H.264 MP4 업로드(blob, readyState 4) 후 16:9 스테이지 729×410·비디오 727×408, 중앙 non-dark **0.699(contain) → 1.000(cover)**, 9:16 full/half 비율 0.563, 오류 0 — 계약 단언 4개 추가
- [x] **프리뷰 자막·스티커 그래픽** — 실제 자막 2줄·좌측 정렬(42→15.91px, 75.6×44.5)과 ♥ 스티커(148→56.06px, 71.2×76.2)를 스테이지 729.3×410.2 안에 렌더, fallback 1/1→0/0·실제 그래픽 0/0→1/1, 자막 흰 픽셀 421/3,496·스티커 금색 1,326/5,544, 오류 0 — 계약 테스트 1개 추가
- [x] **프리뷰 그래픽 9:16·키프레임/회전/블렌드·색보정** — 9:16(230.8×410.2, 0.5625)에서 자막 #FFB000·스티커 ★의 키프레임(0.37s **16.5°/1.1266/0.9375**, 정점 **-24°/1.0/0.6**)·blend(screen/lighten)·stage 내부를 실측(오류 0). 자막 Mono 채도 **124.3→7.78**, 스티커 Vivid **113.59→174.55**를 확인하고, Rust `build_text_layer`가 `color_grade_chain`을 누락해 내보내기만 색보정을 잃던 버그를 수정(프로덕션 자막 체인 A/B 채도 **75.67→0.00**, max 116→0) — Rust 테스트 1개·npm 계약 1개 추가
- [x] **긴 자막 자동 줄바꿈·overlay/multiply RGB 정합** — TS/Rust 공용 결정적 줄바꿈(48px 혼합 캡션 2줄 [442,158]·9:16 [136,50], 42px 한글 80자 35/35/10, FFmpeg textfile 일치·2줄 밴드 [279,295]/[297,313])과 GBRAP `overlay=format=gbrp`+`split=2`+`maskedmerge` 경로를 적용; multiply [40,50,26] vs 프리뷰 [42,51,29] Δmax 3, overlay [81,100,89] vs [83,102,90] Δmax 2, 알파 밖 [51,102,153] Δ0, 오류 0 — 계약 테스트 2개 추가·Rust 단위 1개/실렌더 2개 추가
- [x] **프리뷰 페이드 인/아웃** — 실제 2.0s 320×320 H.264(blob·readyState 4)에 fadeIn/Out 0.8s를 UI로 설정해 seek 0.2/0.4/0.8/1.2/1.6/1.8s에서 opacity **1.000×6 → 0.25/0.50/1.00/1.00/0.50/0.25**으로 수정; Rust `clip_fades` max/clamp 의미와 일치, 페이드 중 하위 레이어 컬링 방지 — 계약 테스트 1개 추가
- [x] **전체 클립 페이드 컨트롤** — Inspector의 Fade in/out을 Audio 전용에서 Effects 공용 섹션으로 이동해 video·image·text·sticker·audio에 노출; 실제 4종 0.8s fade로 seek opacity **0.25/0.50/1.00/1.00/0.50/0.25**, 오류 0 — 계약 테스트 1개 추가
- [x] **프레임 스텝·정지 스크럽 비디오 동기화** — 60fps 프로젝트에서 Next frame 6회(누적 0.100s) 후 main currentTime **0.000 고정 → 0.017/0.033/0.050/0.067/0.083/0.100s** 즉시 추종, Prev 2회 0.083/0.067, 9:16 bg 0.067→0.083 일치, 오류 0 — 계약 테스트 1개 추가
- [x] **프리뷰 크로마키** — 실제 640×360 H.264 영상과 같은 프레임 PNG(blob·readyState 4)에서 UI Chroma key ON 시 초록 비율 **0.8069→0.0000(영상) / 0.8066→0.0000(이미지)**, 피사체 non-dark **0.9973→0.1927/0.1921**, OFF 재전환 시 0.8069/0.8066 복원, media filter `url("#studio-chroma-…")`, 오류 0; FFmpeg 96×96 그리드 5조합 평균 Δ **6.83/4.78/6.66/3.77/1.50**(기존 56.37/28.04/93.00/143.59/2.94), Inspector `Edge blend` 추가 — 계약 테스트 1개 추가(기존 1개 갱신)
- [x] **J/K/L 2×·4×·역재생 미리보기** — 실제 640×360 30fps H.264 5.0s에서 forward 1×/2×/4× playbackRate **1/2/4**, 4× currentTime 보정 **4→0회**·readyState **1→4**, 클립 2××셔틀 4×의 8× 반영(**4→8**), 역재생 currentTime **-0.20/-0.40/-0.53s** 추종, 6모드 **60.0fps·최대 16.8ms·>50ms 0**·오류 0 — 계약 테스트 1개 추가
- [x] **Shorts 배경 블러 다중 레이어·동영상 일치** — preview의 bg `z-index:0`/fg `z-index:1` 묶음이 클립별 Rust overlay 순서(bg→fg)와 어긋나 상위 클립의 blur 배경이 하위 클립 fg를 덮지 못하던 문제를 z-index 제거(DOM 순서)로 수정; 2클립(상단 동영상/이미지+하단 cover) 실측 채널 Δ 141→4(이미지)·5(동영상), 오류 0 — 계약 단언 3개 추가
- [x] **Shorts 배경 블러 색보정 preview/export 일치** — preview CSS `saturate(1.15)`와 export `eq=brightness=-0.10:saturation=1.06` 불일치를 Rust `boxblur=24:2,eq=saturation=1.15`로 정합; 4색 실측 채널 평균 Δ **33.58→2.42**(최대 47→6), alpha 0.82 동일 — 계약 단언 3개·Rust plan 단언 추가
- [x] **프리뷰 오디오 gain >1(WebAudio)** — `HTMLAudioElement.volume` 1 상한으로 200%·normalize·중첩 gain이 preview에서 1로 clamp되던 문제를 공용 `AudioContext`의 `GainNode` 경로로 수정(요소 volume 1 유지·노드 gain이 실제 mix, WebAudio 미지원 시 volume 폴백); 실제 0.25 진폭 48kHz 1kHz 사인 4.0s에서 gain 0.5/1/2 → 적용 gain 0.5/1/2·분석 peak **0.125/0.250/0.500**·오류 0 — 계약 단언 8개 추가
- [x] **미디어 허용목록 일치** — 피커 `accept`·네이티브 필터·`assetKindForMime`·Rust `extension_kind`가 모두 받는 `gif·bmp·oga·m4a·aac·flac`을 `STUDIO_MEDIA_EXTENSIONS`(18종)에 추가하고 `accept`를 같은 배열에서 파생; 실제 m4a/aac/flac/ogg/oga/gif/bmp 7파일 UI 업로드·재생(오디오 5개 readyState 4·images 2개 640×360·0.655s 재생)·오류 0 — 계약 테스트 1개 갱신
- [x] **프리뷰 오디오 실제 재생** — 실제 48kHz stereo PCM WAV 8.0s·4.0s(blob·readyState 4)를 UI로 업로드해 1×/2×/4× 셔틀 playbackRate **1/2/4**, 정지·paused seek currentTime **2.000s**, 역재생 currentTime **2.118→1.875s** 추종, 0.8s fade gain **0.250/0.500/1.000/0.500/0.250**, 음악+보이스 ducking **0.280/1.000**(meter 128%), 오류 0 — 계약 테스트 1개 추가
- [x] **프리뷰 오디오 무음·음소거 더킹 제외** — 실제 4.0s FLAC·OGG·M4A(AAC) 3클립 동시 타임라인에서 volume 0 voice가 preview ducking을 오발동하던 문제를 `audioMixAt`/`audioGainAt`의 `clip.volume <= 0.0001`·`asset.hasAudio === false` 제외로 Rust 믹서와 정합; 수정 전 bed gain **0.175/0.280·meter 46%** → 수정 후 **0.625/1.000·meter 163%**, 2×/4× `playbackRate` **2/4**·readyState 4, 음소거 해제 시 3개 동시 재생 gain **0.175/0.280/1.000**·분석 peak **0.0700/0.0711/0.2557**, 오류 0 — 계약 테스트 1개 추가
- [x] **프리뷰 영상 내장 오디오 판정** — 브라우저 미디어 import가 모든 video를 `hasAudio:true`로 표기해 무음 `green.mp4`도 `<audio>`를 마운트하고 0.28 ducking을 오발동하던 문제를 Chromium `captureStream()`·Firefox `mozHasAudio`·Safari `audioTracks` 트랙 판정으로 수정; 실제 H.264+AAC `clip_a.mp4` 내장 오디오 재생(readyState 4·2×/4× rate **2/4**·peak **0.1297**), 무음 `green.mp4`는 audio 요소 **0**·bed gain **0.280→1.000**·meter **128%→100%**, 오류 0 — 계약 테스트 1개 추가
- [x] **프리뷰 내장 오디오 A/V 동기** — 별도 `<audio>`가 오클루전 컬링 중에도 재생되는 구조를 유지하면서 전방 재생 영상이 같은 클립 audio `currentTime`을 기준 시계로 추종(0.5s target 폴백·0.12s seek/350ms 쿨다운·±0.25 rate nudge); 실제 H.264+AAC `clip_a.mp4` 1×/2×/4× 3회 A/V max **0.076~0.094s**(수정 전 0.158/0.196s)·영상 seek **0/0/0**·오류 0, 기존 bed/ducking/peak 유지 — 계약 테스트 1개 추가
- [x] **Shorts/Reels 배경 블러 프리뷰** — 실제 320×320 H.264 9:16에서 배경 `<video>` 마운트 직후 currentTime 1.200=본문 1.200, seek 0.400=0.400, fadeIn 0.8s 중 opacity 0.410(본문 0.500), 재생 후 0.958=0.958·loop false·readyState 4·오류 0 — 계약 테스트 1개 추가
- [x] **E4 범용 내보내기 프리셋** — YouTube 1080p60 / 4K60, Shorts·Reels 9:16(배경 블러), Discord 8MB / 25MB(2-pass 상한), Clip SNS 300MB, H.264/HEVC/AV1 코덱 오버라이드 — 계약 테스트 1개 + FFmpeg 실측 8개 케이스 통과
- [x] **2단 UX** — 기존 간편 편집(트리밍) 유지 + `고급 편집(Studio)` 버튼으로 진입, 완성본을 기존 SNS `PublishForm`으로 연결 — 계약 테스트 1개 통과
- [x] **범용 미디어/프로젝트 관리** — 미디어 빈 피커 + 드래그&드롭(비디오/이미지/오디오), 새 프로젝트·저장·불러오기·삭제, 자동 저장 + 복구 초안 UI — 계약 테스트 3개 통과
- [x] **i18n/테마/접근성** — Studio 키 ko/en 동일 트리(>120키), dark/light 토큰 세트, headless 실측 WCAG AA 위반 0 — 계약 테스트 2개 + 대비 감사 8회 통과
- [x] **Rust 백엔드** — 13개 studio 커맨드 등록(bindings·mock·tauriCore·main.rs 정합), `filter_complex_script`·GPU 우선/저우선순위·2-pass·효과 필터 경로, 경로 이탈/확장자/용량 검증 — 계약 테스트 3개 + cargo 통과
- [x] **Linux VA-API 하드웨어 인코딩 실측** — Intel Haswell iGPU(`/dev/dri/renderD128`)에서 uncapped H.264 `h264_vaapi` 실제 렌더(`gpu=true`, passes=1), 같은 타임라인 CPU 2-pass(libx264) 대비 SSIM 0.996168, 5,636ms vs 39,181ms
- [x] **용량 상한 GPU 우선 경로 실측** — Discord 8MB 계열 요청에 2MB 상한(6.0s 1280×720@30)으로 VA-API 단일 패스 VBR(`h264_vaapi`, `gpu=true`, passes=1) **1,773,882 B**·18.9s, 같은 요청 소프트웨어 2-pass(libx264) 1,891,152 B·29.5s, SSIM **0.988005**; 1MB 케이스도 555,062 B로 상한 충족
- [x] **1080p·25MB·장시간 상한 실측 + 불가능 상한 즉시 거부** — UI `discord-25mb` 요청(1080p30·12s·25MB·10Mbps) GPU **15,458,170 B**·15.9s(소프트웨어 2-pass 15,134,669 B·40.2s, SSIM **0.996800**), 1080p·30s·25MB **24,301,641 B**, 720p·30s·8MB **7,692,569 B** — 모두 `h264_vaapi` 단일 패스; 300s 타임라인에 8MB 상한처럼 80kbps 바닥으로도 못 맞추는 요청은 인코딩 전 즉시 오류(`cap_video_budget_kbps`)
- [ ] Windows/macOS 패키징·실측, NVENC/AMF/QSV/VideoToolbox·VA-API HEVC/AV1 가속 실측 (미검증)

## 최종 테스트 · 빌드 (2026-12-28 00:12 KST)

| 항목 | 결과 | 로그 |
|---|---|---|
| `npm test` | **95 passed / 0 failed** (studio 계약 39개 포함) | `av-sync-npm-test.log` |
| `npm run build` | 통과 (`tsc --noEmit` + vite build, index 461.53 kB / gzip 146.10 kB) | `av-sync-npm-build.log` |
| `cargo test studio::tests` | **12 passed / 0 failed / 8 ignored** (신규 `long_captions_wrap_identically_to_preview_and_use_rgb_blends` 포함) | `caption-blend-cargo-unit.log` |
| `caption_wrap_render_evidence` | **1 passed** (640×360@30 실렌더, 2줄 `[279,295]/[297,313]`, textfile 일치, 10,294 B) | `caption-blend-cargo-caption.log` |
| `rgb_blend_render_evidence` | **1 passed** (multiply Δmax 3·overlay Δmax 2 vs CSS, alpha-box 밖 Δ 0) | `caption-blend-cargo-rgb.log` |
| `real_multitrack_render_evidence` | **1 passed** (4.8s, 640×360@30, 624,947 B, 18.37s, GBRAP/overlay/multiply·긴 자막 textfile 일치) | `caption-blend-cargo-multitrack.log` |
| 프리뷰 내장 오디오 A/V (headless Chrome 159) | 1×/2×/4× 3회 A/V max **0.052~0.094s**, 4× **0.076/0.087/0.094s**, 영상 seek **0/0/0**, 오류 0 | `av-sync-summary-{1,2,3}.json` |
| stress 64트랙 재생 | **60.0/59.6/60.0fps**, 최대 16.8/33.4/16.8ms, >50ms 0, 레이어 1, 오류 0 | `av-sync-play.json` |
| 프리뷰 실측 (headless Chrome 159) | 오류 0, 16:9 2줄 `[442,158]`·9:16 2줄 `[136,50]`, multiply `[42,51,29]`·overlay `[83,102,90]` | `caption-blend-preview-run.log` / `caption-blend-preview-summary.json` |
| `cargo test` (전체) | **112 passed / 0 failed / 14 ignored** (이번 2개 테스트 추가 전 기존 로그) | `cargo-test-full.log` |

실행 예:
```bash
cd launcher && PATH=/opt/node22/bin:$PATH npm test && PATH=/opt/node22/bin:$PATH npm run build
cd launcher/src-tauri && CARGO_TARGET_DIR=/mnt/ssd240/build/cargo-target/fullmoon-studio \
  FULLMOON_STUDIO_SCRATCH=/mnt/ssd120/build/fullmoon-studio/test-tmp cargo test
```

## FFmpeg 실제 렌더 실측 (프로덕션 `studio_render` 경로, `outputs/export-presets-summary.json`)

E4 프리셋 실측(05:53) 당시에는 GPU 후보 목록에 VA-API가 없어 전부 소프트웨어 폴백(`gpu=false`, libx264/libx265/libaom-av1)으로 실행됐다. 이후 VA-API 경계를 추가해 uncapped H.264 경로의 실측을 확보했고, 이어서 용량 상한 프리셋도 GPU 우선(단일 패스 VBR + 상한 검증)으로 시도하도록 확장했다(아래 두 절). 상한 초과 또는 GPU 부재 시에는 기존 소프트웨어 2-pass(libx264)가 보장 경로다.

| 케이스 | 출력 | 해상도@fps | 인코더 | 패스 | 재생시간 | 실제 크기 | 소요 |
|---|---|---|---|---|---|---|---|
| youtube-1080p60 | `outputs/export-youtube-1080p60.mp4` | 1920×1080@60 | libx264 | 1 | 1.50s | 663,099 B | 6.3s |
| youtube-4k60 | `outputs/export-youtube-4k60.mp4` | 3840×2160@60 | libx264 | 1 | 0.75s | 826,545 B | 11.8s |
| shorts-9x16 | `outputs/export-shorts-9x16.mp4` | 1080×1920@60 | libx264 | 1 | 1.50s | 410,290 B | 11.4s |
| discord-8mb | `outputs/export-discord-8mb.mp4` | 1280×720@30 | libx264 | **2** | 12.0s | **7,494,826 B (<8MB)** | 18.7s |
| discord-25mb | `outputs/export-discord-25mb.mp4` | 1920×1080@30 | libx264 | **2** | 12.0s | **23,457,164 B (<25MB)** | 36.9s |
| clip-sns-300mb | `outputs/export-clip-sns-300mb.mp4` | 1280×720@60 | libx264 | **2** | 2.0s | 2,979,766 B | 5.7s |
| codec-hevc | `outputs/export-codec-hevc.mp4` | 640×360@30 | libx265 | 1 | 1.0s | 103,435 B | 2.4s |
| codec-av1 | `outputs/export-codec-av1.mp4` | 640×360@30 | libaom-av1 | 1 | 1.0s | 102,693 B | 2.8s |

- 실행 로그: `cargo-render-presets.log` (1 passed, 103.39s), 케이스별 `outputs/export-*.{ffprobe.json,filter.txt,mp4,*.png}` 존재 확인
- 멀티트랙 렌더: `cargo-render-multitrack.log` (1 passed, **16.87s**) → `outputs/evidence-multitrack.mp4` (640×360@30, 4.8s, 770,897 B), 0.5/1.5/3.0s 프레임(`evidence-multitrack-*.png`) **육안 확인** — 블렌드 레이어가 비활성 구간/부분 투명도에서 원본을 오염시키던 마젠타 결함은 `maskedmerge` 기반 알파 마스킹으로 수정 완료
- 한계(정직): 4K60은 0.75s, 2-pass 상한은 12s 소재 기준이다. 긴 실사 영상에서의 소요 시간·용량 수렴은 미검증이며, GPU 인코더는 Linux VA-API H.264만 실측했다(NVENC/AMF/QSV/VideoToolbox와 VA-API HEVC/AV1은 미검증).

## Linux VA-API 하드웨어 인코딩 실측 (2026-12-27 06:16~06:37 KST)

- **수정(fix-first)**: `gpu_encoder_candidates()`에 `h264_vaapi`/`hevc_vaapi`/`av1_vaapi` 추가 — 이전에는 NVENC/QSV/AMF/VideoToolbox만 있어 Linux에서 GPU를 전혀 시도하지 않았다. `vaapi_device()`(`FULLMOON_VAAPI_DEVICE` 우선·빈 값이면 비활성, 미지정 시 `/dev/dri/renderD*` 중 RW open 가능한 최저 index), `write_vaapi_filter_script()`(소프트웨어 타임라인 그래프 뒤에 `;[vout]format=nv12,hwupload[vout_vaapi]`만 append), VA-API 전용 probe(`-vaapi_device … -vf format=nv12,hwupload -c:v <enc> -b:v 600k -f null -`), `codec_args()`의 `-rc_mode VBR`·HEVC `hvc1`/AV1 `av01` 태그, `ffmpeg_pass_args()`의 스크립트/라벨/pix_fmt 분기, GPU 실패 시 기존 소프트웨어 폴백 유지. (capped 경로는 다음 절에서 GPU 우선으로 확장)
- **호스트**: Intel Haswell iGPU(i915, PCI `8086:0412`), `/dev/dri/renderD128`(root:render 660). 하네스가 실행 중 `sudo chmod 666` 후 종료 트랩으로 660 복원. 프로덕션에서는 사용자 RW 권한이 없으면 자동으로 소프트웨어 폴백한다.

| 케이스 | 소재 | 해상도@fps | 인코더 | gpu | 패스 | 크기 | 소요 | 출력 |
|---|---|---|---|---|---|---|---|---|
| vaapi-h264 | 3.0s | 1280×720@30 | **h264_vaapi** | **true** | 1 | 2,595,454 B | **5,636 ms** | `outputs/vaapi-h264.mp4` |
| vaapi-cpu-reference | 3.0s | 1280×720@30 | libx264 | false | 2 | 2,320,323 B | 39,181 ms | `outputs/vaapi-cpu-reference.mp4` |
| vaapi-fallback-h264 | 2.0s | 1280×720@30 | libx264 | false | 1 | 477,673 B | 130,524 ms | `outputs/vaapi-fallback-h264.mp4` |

- GPU vs CPU 기준 SSIM(같은 타임라인): **All 0.996168** (Y 0.996573 / U 0.995257 / V 0.995458) — `outputs/vaapi-evidence-summary.json`
- 폴백 검증: `FULLMOON_VAAPI_DEVICE=""`로 VA-API를 끄면 `vaapiDevice: null`, `libx264`, `gpu=false` — `outputs/vaapi-fallback-summary.json`
- 필터 그래프: `outputs/vaapi-h264.filter.txt`(소프트웨어 타임라인 원본) / `outputs/vaapi-h264.filter-vaapi.txt`(hwupload 추가본). 모든 타임라인 효과는 소프트웨어 유지, 최종 출력만 NV12 업로드.
- 실행/로그: `vaapi-harness/run.sh` → `vaapi-run.log`(unit 9 passed/4 ignored, GPU 1 passed 47.68s, fallback 1 passed 131.44s), 빌드 `vaapi-cargo.log`, `vaapi-fallback-cargo.log`
- 테스트: `studio::tests` 9 passed / 4 ignored — 신규 비ignored `vaapi_upload_runs_after_the_software_timeline_graph`, ignored `real_vaapi_gpu_encode_evidence`·`real_vaapi_fallback_evidence`; npm 계약에 `h264_vaapi`·`format=nv12,hwupload` assert 추가
- 한계(정직): 이 Haswell에서 VA-API는 H.264만 실측했다(`hevc_vaapi` probe rc=218 실패 → 후보 실패 시 소프트웨어 폴백, AV1 VA-API도 미검증). NVENC/AMF/QSV/VideoToolbox는 이 호스트에 없어 미검증. 입력 fixture는 lavfi 합성 `clip_a.mp4`지만 렌더는 프로덕션 `render_core`를 통과한 실제 GPU 인코딩이다. 소요 시간은 공유 호스트 부하 상태 측정치다. 용량 상한 경로는 다음 절 참고.

## 용량 상한 GPU 우선 경로 실측 (2026-12-27 07:15~07:35 KST)

- **수정(fix-first)**: GPU 루프가 `if !capped` 뒤에 있어 Discord 8MB/25MB·Clip SNS 300MB 같은 용량 상한 프리셋은 하드웨어 인코더를 아예 시도하지 않았다(항상 소프트웨어 2-pass). 상한 유무와 무관하게 GPU 후보를 먼저 probe·시도하고, GPU는 단일 패스 VBR(`-b:v/-maxrate/-bufsize`, VA-API `-rc_mode VBR`)로 인코딩한 뒤 결과 바이트를 검사한다. 상한 초과 시 `shrink_rate_for_cap()`(0.88 안전계수)으로 감속해 1회 재시도, 그래도 초과하거나 GPU가 없으면 다음 후보 → 소프트웨어 2-pass 폴백(기존 4회 감속 루프)으로 상한을 보장한다.
- **회귀 방지**: `shrink_rate_for_cap` 단위 테스트(4885kbps·8.4MB/8MB → 4094kbps, 64/80000 clamp), 상한 VA-API 인자 assert(`-b:v/-maxrate/-bufsize`, `-crf` 없음), npm 계약에 `if !capped` 금지·`shrink_rate_for_cap` assert 추가. 기존 E4 실측 테스트의 "이 호스트에 HW 인코더 없음" 가정을 HW 인코더 허용(HEVC/AV1 VA-API·capped 단일 패스 포함)으로 일반화.
- **실행**: `vaapi-capped-harness/run.sh` → `vaapi-capped-run.log` (1 passed, 60.77s; `FULLMOON_STUDIO_VAAPI_CAP=1`, 렌더 노드 chmod 666 후 종료 시 660 복원)

| 케이스 | 요청 | 해상도@fps | 인코더 | gpu | 패스 | 크기 | 소요 | 출력 |
|---|---|---|---|---|---|---|---|---|
| vaapi-capped-gpu | 6.0s, cap 2MB | 1280×720@30 | **h264_vaapi** | **true** | 1 | **1,773,882 B** | 18,927 ms | `outputs/vaapi-capped-gpu.mp4` |
| vaapi-capped-software | 6.0s, cap 2MB (`FULLMOON_VAAPI_DEVICE=""`) | 1280×720@30 | libx264 | false | 2 | 1,891,152 B | 29,503 ms | `outputs/vaapi-capped-software.mp4` |
| vaapi-capped-tight | 1.0s, cap 1MB | 1280×720@30 | h264_vaapi | true | 1 | 555,062 B | 3,912 ms | `outputs/vaapi-capped-tight.mp4` |

- GPU(단일 패스 VBR) vs 같은 요청 소프트웨어 2-pass SSIM: **All 0.988005** (Y 0.990182 / U 0.983277 / V 0.984027). 세 출력 모두 상한 이하(≤2,000,000 B / ≤1,000,000 B), `h264 1280×720 yuv420p` — `outputs/vaapi-capped-summary.json`
- 1.5s 프레임(`outputs/vaapi-capped-{gpu,software}-1.5s.png`) 육안 대조: 색상바·타임코드·이동 요소 위치 일치, GPU 출력이 약간 부드러움(낮은 비트레이트 단일 패스)
- 한계(정직): 측정 3케이스 모두 VA-API 첫 시도에서 상한 이내에 들어와 감속 재시도는 발동하지 않았다(재시도 분기는 단위 테스트로만 검증, 실기 발동 미관측). 상한 GPU 경로는 2-pass가 아닌 단일 패스 VBR이므로 소프트웨어 2-pass 대비 SSIM 0.988로 화질 차이가 0은 아니다. 1280×720@30·2MB/1MB 상한의 합성 소재 실측이며, 1080p·25MB·장시간은 다음 절에서 실측했다. 이 공유 호스트 측정에서 GPU 18.9s vs 소프트웨어 29.5s로 속도 이득은 부하에 따라 달라질 수 있다.

## 1080p · 25MB · 장시간 용량 상한 실측 (2026-12-27 07:46~08:11 KST)

- **수정(fix-first)**: 장시간 타임라인 + 작은 상한은 `(cap × 0.94 × 8)/(duration × 1000) − 128kbps` 예산이 80 kbps 바닥(코덱 인자 clamp) 미만이 되어 어떤 시도도 상한을 맞출 수 없는데도, 기존에는 GPU 2회 시도 + 소프트웨어 2-pass 4회(최대 8회 인코딩)를 모두 돌린 뒤에야 실패했다. `cap_video_budget_kbps()`로 같은 예산을 계산해 80 kbps 미만이면 **인코딩·미디어 probe 전에 즉시 오류**(`a {cap} MB cap cannot fit a {duration}s timeline … shorten the timeline or raise the cap`)로 거부한다. GPU 감속 재시도도 유효 비트레이트(`max(80)`)가 그대로면 중복 시도를 건너뛴다. 예산 계산은 기존과 동일(가능한 경우 반올림 포함 동일 값)하며 `audio_kbps` 상수는 `CAPPED_AUDIO_KBPS`로 통합.
- **회귀 방지**: `cap_that_cannot_fit_the_timeline_fails_fast`(300s·8MB → 2초 내 오류, 메시지 확인), `cap_video_budget_kbps` 경계(280s 가능/300s 불가/0초 불가), npm 계약에 `cap_video_budget_kbps` assert 추가.
- **실행**: `vaapi-hd-harness/run.sh` → `vaapi-hd-run.log` (1 passed, 120.27s; `FULLMOON_STUDIO_VAAPI_HD=1`, 렌더 노드 chmod 666 후 종료 시 660 복원)

| 케이스 | 요청(UI 프리셋 형태) | 해상도@fps | 인코더 | gpu | 패스 | 크기 | 소요 | 출력 |
|---|---|---|---|---|---|---|---|---|
| vaapi-hd25-gpu | 12.0s, 25MB cap, 10 Mbps (`discord-25mb`) | 1920×1080@30 | **h264_vaapi** | **true** | 1 | 15,458,170 B | 15,898 ms | `outputs/vaapi-hd25-gpu.mp4` |
| vaapi-hd25-software | 같은 요청, VA-API 비활성 | 1920×1080@30 | libx264 | false | 2 | 15,134,669 B | 40,204 ms | `outputs/vaapi-hd25-software.mp4` |
| vaapi-long30-gpu | 30.0s, 8MB cap, 4 Mbps (`discord-8mb`, 예산 1877kbps) | 1280×720@30 | h264_vaapi | true | 1 | **7,692,569 B (<8MB)** | 18,841 ms | `outputs/vaapi-long30-gpu.mp4` |
| vaapi-hd25-long30-gpu | 30.0s, 25MB cap, 10 Mbps (예산 6138kbps) | 1920×1080@30 | h264_vaapi | true | 1 | **24,301,641 B (<25MB)** | 38,054 ms | `outputs/vaapi-hd25-long30-gpu.mp4` |

- 1080p GPU(단일 패스 VBR) vs 소프트웨어 2-pass SSIM: **All 0.996800** (Y 0.997433 / U 0.995364 / V 0.995703) — `outputs/vaapi-hd-long-summary.json`
- 1080p 12s GPU 15.9s vs 소프트웨어 2-pass 40.2s(약 2.5×); 1080p 30s·720p 30s도 첫 GPU 시도에서 상한 이내(감속 재시도 미발동)
- 1.5s 프레임(`outputs/vaapi-hd25-{gpu,software}-1.5s.png`) 육안 대조: 색상바·타임코드·이동 요소 일치, GPU 출력이 약간 부드러움
- 한계(정직): 입력은 5.0s 합성 `clip_a.mp4`를 3~6회 이어 붙인 12~30s 타임라인이며 실사 영상이 아니다. 1080p 30s는 상한의 97.2%(24.30/25MB)로 여유가 2.8%뿐이라 더 긴 타임라인·고비트레이트에서 VBR 변동이 커지면 감속 재시도나 소프트웨어 2-pass 폴백이 발동할 수 있다(실기 미관측). '장시간'은 30s까지이고 수 분~수십 분 영상의 수렴은 미검증이다. 80 kbps 바닥은 앱이 정의한 최소 비트레이트이며, 그 이하에서도 맞출 수 있는 초저화질 인코딩은 시도하지 않는다.

## Headless Chromium 시각 · 성능 검증

- 대상: production preview(`http://127.0.0.1:5932`, vite preview) + mock 코어의 `?studio=stress` (64트랙 × 256클립, 42.59s), 1600×1000, Chrome headless shell 159.0.8154.112
- 스크립트: `launcher/scripts/studio-evidence.mjs` → `studio-evidence-summary.json`, `studio-evidence-prod.log`, `bench/studio-timeline-bench.json`, `bench/studio-contrast.json`

### 스크린샷 10장 (전수 육안 확인 — `screenshots/`)

`studio-dark-ko-16x9`, `studio-light-ko-16x9`, `studio-dark-en-16x9`, `studio-light-en-16x9`, `studio-dark-ko-9x16`, `studio-light-en-9x16`, `studio-dark-ko-clip-selected`, `studio-dark-ko-export-dialog`, `studio-dark-ko-export-discord8`, `studio-light-en-projects-dialog`

- 레이아웃 깨짐/잘림 없음. 9:16 스테이지, 내보내기 프리셋(7종·코덱 선택·메타 4필드), Discord 8MB 선택 시 1280×720@30·4000kbps·8MB·2-pass 표기, 프로젝트 다이얼로그 빈 상태 문구 확인
- WCAG AA 대비 감사 8회: **위반 0건**, 최소 대비 dark **5.19:1** / light **4.68:1**

### 64트랙×256클립 벤치마크

| 구간 | fps | mean | p95 | p99 | >50ms |
|---|---|---|---|---|---|
| idle | **60.0** | 16.66ms | 16.7ms | 16.8ms | 0 |
| scroll | **59.6** | 16.78ms | 16.7ms | 16.8ms | 0 |
| play | **60.0** (3/3회) | 16.67ms | 16.7ms | 16.8ms | 0 |
| zoom(연속 편집) | **59.9** | 16.69ms | 16.7ms | 16.8ms | 0 |

- 가상화: DOM에 8/64 트랙 행 · 24개 클립만 렌더(전체 1420 노드)
- 프리뷰 오클루전 컬링: 0.7s 시점의 47개 활성 레이어 중 완전히 가려지는 46개를 마운트하지 않아 프리뷰 DOM 레이어가 47→**1**로 감소. 이전 재생 51.9fps·p99 99.9ms·>50ms 3프레임 → 최종 빌드 3회 실측 60.0/60.0/60.0fps·최대 16.8ms·>50ms 0프레임(`play-cull-summary.json`, `play-cull-evidence.log`, io avg10 3.33·타 빌드 0). 동일 measureRaf 구간(250ms 워밍업+2500ms)으로 재측정했으며 idle/scroll/zoom 행은 직전 전체 벤치마크 값을 유지했다.
- 재생 검증(이번 보강): 재생 클릭 후 2.71s 동안 타임코드 `00:00.00 → 00:02.71`, 버튼 `재생 → 일시 정지`, 플레이헤드 `translateX(119.526px)` 이동 확인. 미달 시 evidence 스크립트가 `errors`에 기록한다
- 액션 지연: low-spec 토글 38.6ms, 트랙 추가 42.0ms, JS heap 30.0MB(사용)/40.8MB(할당)
- 측정 환경: 공유 호스트 loadavg ~3, `/proc/pressure/io` avg10 3.4 (타 레인 빌드 없을 때 순차 실행)

### 이번 세션에서 수정한 결함 (fix-first)

1. **재생 버튼 무반응(치명)** — `togglePlay`가 `setPlaying` 업데이터 내부에서 `setShuttleRate(1)`을 호출해 프로덕션 React 빌드에서 `playing` 전이가 유실됐다(속도 표시만 1×, 재생은 안 됨). 상태 갱신을 모두 top-level로 옮겨 수정.
2. **첫 rAF 틱에서 즉시 정지** — 커밋 시점 `performance.now()`가 첫 rAF 타임스탬프(프레임 시작 시각)보다 클 수 있어 `dt < 0` → `next <= 0` 분기로 재생이 0초에 멈췄다(간헐 재현). `dt`를 0 이상으로 클램프하고 정지 분기를 진행 방향(`rate > 0` / `rate < 0`)으로 제한.
3. **재생 중 60Hz 전체 리렌더 제거** — 플레이헤드를 React state에서 꺼내 `src/studio/playhead.ts`(useSyncExternalStore)로 분리. `StudioPreview`는 리프 구독자(`PreviewStage`·`TransportTimecode`·`ActiveClipsBadge`·`AudioMeter`)만 갱신하고, `PreviewMedia`는 `memo`로 키프레임/전환/비디오/프리즈 클립만 tick마다 리렌더한다. 플레이헤드 라인/룰러 커서는 `left` 대신 `transform: translateX` + `will-change`로 합성. (실제 재생이 되지 않던 이전 46fps 측정은 폐기 — 수정 후 31.4fps → 51.9fps로 개선)
4. **회귀 방지** — `E2: transport clock keeps 60 Hz playhead ticks outside React state` 테스트 추가(npm 78→79), evidence 스크립트에 재생 진행/전송 버튼 상태 검증 추가
5. **64트랙 재생 시작 히치(51.9fps)** — 프리뷰가 활성 레이어 47개를 모두 `<video>`/placeholder로 마운트해 매 프레임 합성했다. `visiblePreviewClipsAt()`이 위에서 아래로 스캔해 정상 블렌드·불투명·전체 화면(위치 0/스케일 1/회전 0/opacity≥0.999, MP4 영상은 스테이지 비율 일치) 레이어를 만나면 그 아래를 컬링한다. 미리보기 URL이 있는 이미지·WebM/MOV(알파 가능), 블렌드/크로마키/키프레임/부분 화면/반투명 레이어는 보수적으로 유지한다. 회귀 테스트 `E2: occlusion culling skips fully covered preview layers conservatively` 추가(npm 79→80)

## 프리뷰 프레임 맞춤(contain/cover) 실측 (2026-12-27 10:05~10:09 KST)

- **수정(fix-first)**: 두 결함이 겹쳐 있었다. (1) Inspector의 `clip.fit` 선택이 프리뷰에 반영되지 않고 `<img>`/`<video>` CSS가 항상 `object-fit: contain`이었다. (2) `.studio-preview-layer.is-media`의 CSS grid 자동 행이 정사각 미디어를 758×758로 키워 760×410 스테이지 밖으로 넘쳤고, 스테이지 자체도 `max-height` 제한 시 폭이 줄지 않아 760×410(1.854)으로 16:9가 깨졌다. 미디어 레이어를 `display:block` + 자식 `position:absolute; inset:0`으로 스테이지 박스에 고정하고, `clip.fit`을 `object-fit`에 연결했으며, 스테이지 스크롤을 size container로 만들어 `width:min(100cqw, 100cqh×ratio, max-width)`로 16:9·9:16·1/2·1/4 비율을 유지했다. 오클루전 컬링도 MP4 contain은 스테이지 비율 일치 시에만, cover는 비율과 무관하게 전체를 덮는 것으로 판정한다.
- **실측 경로**: production preview(`http://127.0.0.1:5932`)에서 새 프로젝트 → UI 파일 입력으로 `fixtures/fit-square.mp4`(320×320 H.264, 3.3KB) 업로드(`blob:` URL) → 타임라인 추가 → 재생 후 일시정지. 이미지 열람 없이 스테이지 PNG 중앙 영역(x 10~90%, y 35~65%, 72,416픽셀)의 RGB만 계산했다.
- **수정 전 재현**: `object-fit`은 contain이었으나 비디오 박스 **758×758**·스테이지 **760×410**, contain/cover 모두 non-dark **1.000**, 5개 x-probe 전부 `[0,255,2]` — fit 전환이 화면에 전혀 반영되지 않았다(`fit-preview-summary.json`의 최초 실패 기록은 동일 경로 재측정으로 대체).
- **수정 후**: 스테이지 **729×410**(16:9), 비디오 **727×408**, contain non-dark **0.699**(좌우 probe `[7,11,26]`, 중앙 `[0,255,2]`) vs cover **1.000**(전 probe `[0,255,2]`), `objectFit=contain/cover`, `videoWidth/Height=320/320`, `readyState=4`, `blob=true`, JS/콘솔 오류 **0**. 9:16 전환 시 full **230.8×410.2**(ratio 0.563), 1/2 스케일 **213.8×380**(0.563), 복귀 후 stress 재생도 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0**로 회귀 없음(`fit-preview-summary.json`, `fit-preview-evidence.log`, `play-cull-summary.json`).
- **회귀 방지**: 계약에 `objectFit: clip.fit`, `--stage-ratio`, size container, absolute media 단언을 추가했고, 오클루전 테스트에 contain 비율 불일치 유지 vs cover 컬링 케이스를 추가했다. `npm test` **80 passed / 0 failed**, `npm run build` 통과(453.24 kB / gzip 142.96 kB).
- 한계(정직): 정사각 H.264 1개 소재의 실제 브라우저 디코딩·fit 경계 실측이며, 대용량·4K·고fps 스크럽 성능과 알파 이미지/WebM·MOV 투명도는 미검증이다.

## 프리뷰 자막·스티커 그래픽 실측 (2026-12-27 10:48~11:08 KST)

- **수정(fix-first)**: `StudioPreview`가 텍스트·스티커 클립에 실제 그래픽 분기가 없어 둘 다 영화 아이콘 placeholder로 떨어졌다. 이제 `clip.text`의 내용·글자색·배경·굵기·정렬·줄바꿈과 `clip.sticker`의 글리프·크기·색·배경을 실제 DOM으로 렌더한다. 글자·스티커 크기는 1920px 논리 캔버스 기준을 스테이지 폭에 맞춰 `100cqw × px/1920`으로 계산하고, 스테이지를 inline-size 컨테이너로 지정했다. 기존 위치/키프레임/회전/스케일/불투명도/블렌드/컬러 프리셋 래퍼는 그대로 적용된다.
- **수정 전 재현**: production preview(`http://127.0.0.1:5932/?studio=stress`, 1600×1000)에서 UI `Add caption`·`Add sticker` 실행 시 `fallbackText=1`, `fallbackSticker=1`, 실제 `.studio-caption=0`, `.studio-sticker=0`; 스테이지 729×410, placeholder 박스 122×150·83×150, 오류 0(`graphic-preview-before.json`).
- **수정 후**: fallback **0/0**, 실제 그래픽 **1/1**. Inspector에서 자막을 `Fullmoon\nClip`·좌측 정렬로 편집해 `font-size=15.9096px`(42/1920×727.3), `white-space=pre-wrap`, 박스 75.6×44.5(stage 내부); 스티커를 ♥로 변경해 `font-size=56.0625px`(148/1920×727.3), 색 `rgb(245,208,110)`, 박스 71.2×76.2(stage 내부) 확인. 스테이지 PNG 픽셀 스캔에서 자막 흰 글리프 **421/3,496**, 스티커 금색 **1,326/5,544**, JS/콘솔 오류 **0**, 스테이지 **729.3×410.2**(content 727×408)(`graphic-preview-summary.json`, `graphic-preview-evidence.log`).
- **회귀 방지**: 계약 테스트 `E3: caption and sticker clips render their actual graphics in preview` 추가(활성 레이어 포함, DOM 분기·스타일·스테이지 컨테이너 단언). `npm test` **81 passed / 0 failed**, `npm run build` 통과(index 453.77 kB / gzip 143.09 kB). stress 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0·오류 0**(io avg10 4.34, 타 대형 빌드 0, 순차 실행), 기존 fit 회귀도 contain 0.699 / cover 1.000·9:16 full/half 0.563·pass true.
- 한계(정직): 16:9·1600×1000에서 자막 2줄·좌측 정렬 1개와 ♥ 스티커 1개를 실측했다. 9:16·키프레임/회전·블렌드·크로마키·모든 자막 프리셋 조합의 그래픽 프리뷰는 미검증이다.

## 프리뷰 페이드 인/아웃 실측 (2026-12-27 11:36~11:42 KST)

- **수정(fix-first)**: `transitionAlpha()`가 `clip.fadeIn`/`fadeOut`을 전혀 읽지 않았고, fadeOut 계산도 crossfade와 transition 중 하나만 선택해 Rust `clip_fades()`의 `max(fadeOut, crossfade, transitionDuration)`·duration clamp와 달랐다. 이제 페이드 인은 `min(duration, max(fadeIn, overlapPrev))`, 페이드 아웃은 `max(fadeOut, crossfade)` 뒤 transition 활성·2클립 이상일 때 `transitionDuration`까지 max하고 duration으로 clamp한다. `previewMediaEqual()`도 fadeIn/fadeOut이 있는 정적 레이어를 memo 조기 반환하지 않게 했으며, `coversPreviewStage()`가 `transformAt()`을 쓰므로 페이드 중 불투명 컬링이 하위 레이어를 숨기지 않는다.
- **수정 전 재현**: production preview(`http://127.0.0.1:5932`, 1600×1000)에 `fixtures/fit-square.mp4`(2.0s 320×320 H.264)를 UI로 업로드·추가(`blob:`, readyState 4)하고 Audio 탭에서 fadeIn=0.8s·fadeOut=0.8s를 설정. 타임라인 seek 0.2/0.4/0.8/1.2/1.6/1.8s의 `.studio-preview-layer.is-media` opacity가 **전부 1.000**이었다(기대 0.25/0.50/1.00/1.00/0.50/0.25), 오류 0(`fade-preview-before.json`).
- **수정 후**: 동일 6개 시점 opacity가 **0.250 / 0.500 / 1.000 / 1.000 / 0.500 / 0.250**으로 측정됐다. UI 슬라이더 값 0.80s·timecode 00:00.20~00:01.80·video readyState 4, JS/콘솔 오류 **0**(`fade-preview-summary.json`, `fade-preview-evidence.log`).
- **회귀 방지**: 계약 테스트 `E3: preview alpha honors explicit fades and matches render max semantics` 추가(explicit fadeIn/Out ramp, crossfade·transition max, overlap fade-in max, 페이드 중 occlusion 유지·종료 후 컬링, memo 조기 반환 방지 단언). `npm test` **82 passed / 0 failed**, `npm run build` 통과(index 453.87 kB / gzip 143.13 kB). stress 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0·오류 0**(io avg10 0.66, 타 대형 빌드 0, 순차 실행), fit 회귀도 contain 0.699 / cover 1.000·9:16 0.563·pass true.
- 한계(정직): 2.0s H.264 1개·16:9에서 UI seek 기반 wrapper opacity를 실측했다. 정지 이미지·자막·스티커의 명시적 fadeIn/Out은 해당 클립 Inspector에 페이드 조절 UI가 노출되지 않아 개별 브라우저 실측을 하지 않았고, 모델 경로만 계약 테스트로 검증했다. 재생 중 fade fps·다중 페이드 레이어 최악 조건은 미검증이다.

## Shorts/Reels 배경 블러 프리뷰 실측 (2026-12-27 11:52~12:03 KST)

- **수정(fix-first)**: 9:16 전환 때만 마운트되는 `.studio-layer-bg video`는 본문 `<video>`와 별도 요소인데, 기존 effect가 `shorts`/`backgroundBlur`/`url` 변경에 재실행되지 않아 새 배경 비디오에 seek·rate·play를 전혀 적용하지 않았다. 배경 래퍼 opacity도 CSS 고정 0.82라 명시적 페이드를 따르지 않았다. 이제 두 `<video>`를 같은 `syncVideo()`로 seek(허용 오차 0.18s)·`playbackRate`·play/pause 동기화하고 `loadedmetadata`에서도 재동기화한다. 배경 비디오의 `loop`를 제거해 클립 범위 안에서만 재생하고, 배경 opacity는 `0.82 × transitionAlpha(clip, siblings, localTime)`으로 계산해 Rust `clip_fades()`의 explicit/crossfade/transition max 의미를 따른다(전경 키프레임 opacity와 독립).
- **수정 전 재현**: production preview(`http://127.0.0.1:5932`, 1600×1000)에 `fixtures/fit-square.mp4`(2.0s 320×320 H.264)를 UI로 업로드·추가(`blob:`, readyState 4)하고 Audio 탭에서 fadeIn=0.8s를 설정한 뒤 9:16 전환. 전환 직후 스테이지 230.8×410.2, bg `currentTime=0.000`(본문 1.200)·`loop=true`, seek 0.400s에서도 bg 0.000(본문 0.400), 짧은 재생 후 pause에서 본문 0.953 vs bg 0.553으로 어긋났다. 배경 래퍼 opacity는 0.400s에서도 0.820(본문 0.500)으로 고정, 오류 0(`blur-preview-before.json`).
- **수정 후**: 같은 조건에서 전환 직후 bg **1.200**=본문 **1.200**(readyState 4·rate 1·loop false), seek 0.400s에서 **0.400**=**0.400**, opacity **0.410**(=0.82×0.500) vs 본문 **0.500**; 500ms 재생 후 pause에서 **0.958**=**0.958**, opacity **0.820** vs 본문 **1.000**, 스테이지 **230.8×410.2**, JS/콘솔 오류 **0**(`blur-preview-summary.json`, `blur-preview-evidence.log`).
- **회귀 방지**: 계약 테스트 `E3: shorts background blur mirrors media transport and clip fades` 추가(0.82×transitionAlpha 0.41 검증, 배경 effect 의존성·`syncVideo`·`loadedmetadata`·`loop` 제거·고정 CSS opacity 제거 단언). `npm test` **83 passed / 0 failed**, `npm run build` 통과(index 453.96 kB / gzip 143.17 kB). stress 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0·오류 0**(io avg10 1.76, 타 대형 빌드 0, 순차 실행), fit 회귀도 contain 0.699 / cover 1.000·9:16 full/half 0.563·pass true(io avg10 1.48)(`blur-preview-play.json`, `blur-preview-fit-regression.json`).
- 한계(정직): 실제 H.264 1개·1× 재생에서 시간 동기화와 seek 기반 fade를 실측했다. 2×/4×·역재생, 정지 이미지 배경, 키프레임 opacity 병행, 다중 클립 최악 조건은 미검증이다. CSS 배경 필터(`blur(24px) saturate(1.15)`)와 FFmpeg 필터(`boxblur=24:2,eq=brightness=-0.10:saturation=1.06`)의 픽셀 단위 등가성도 미검증이다.

## 전체 클립 페이드 컨트롤 실측 (2026-12-27 12:16~12:37 KST)

- **수정(fix-first)**: `fadeIn`/`fadeOut`은 전경 opacity·Rust `clip_fades()`·오디오 `afade`가 공유하는 클립 속성인데, Inspector는 Audio 탭에만 컨트롤을 두었고 Audio 탭은 media/audio에만 노출돼 image·text·sticker는 UI에서 페이드를 편집할 수 없었다. 단일 Fade 섹션을 Effects 탭으로 옮겨 모든 클립 종류가 같은 위치에서 0~5s Fade in/out을 편집하게 하고 Audio 탭의 중복 컨트롤을 제거했으며 `studio.fade` i18n 키를 ko/en에 추가했다.
- **수정 전 재현**: production preview(`http://127.0.0.1:5932`, 1600×1000)에서 실제 `fixtures/overlay.png` 이미지와 UI 자막·스티커를 추가하고 모든 Inspector 탭을 스캔. video는 Fade in/out이 Audio 탭에만 1/1(Effects 0/0), image는 Transform/Effects 전부 0/0, 수정 전 caption은 Transform/Effects/Text 전부 0/0, sticker는 Transform/Effects/Sticker 전부 0/0로 페이드를 설정할 수 없었다(`fade-visual-before.json`).
- **수정 후**: video·image·caption·sticker 모두 Effects 탭에 Fade in/out **1/1**, 슬라이더 **0.80s/0.80s**로 설정됐다. video(2.0s) seek 0.2/0.4/0.8/1.2/1.6/1.8s, image(5.0s) 0.2/0.4/1.2/4.2/4.6/4.8s, caption(3.0s) 0.2/0.4/1.2/2.2/2.6/2.8s, sticker(2.5s) 0.2/0.4/1.0/1.7/2.1/2.3s에서 opacity가 모두 **0.250 / 0.500 / 1.000 / 1.000 / 0.500 / 0.250**, JS/콘솔 오류 **0**(`fade-visual-summary.json`, `fade-visual-evidence.log`).
- **회귀 방지**: 계약 테스트 `E3: fade controls are available for every visual clip kind` 추가(image/text/sticker 0.8s opacity ramp, Effects 단일 Fade 섹션, Audio 중복 제거, `studio.fade` i18n 키 단언). `npm test` **84 passed / 0 failed**, `npm run build` 통과(index 454.06 kB / gzip 143.19 kB). stress 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0·오류 0**(io avg10 2.25, 타 대형 빌드 0, 순차 실행), fit 회귀도 contain 0.699 / cover 1.000·9:16 full/half 0.563·pass true(io avg10 5.71)(`fade-visual-play.json`, `fade-visual-fit-regression.json`).
- 한계(정직): 1× 일시정지 seek 6지점에서 실제 브라우저 opacity를 실측했다. 재생 중 다중 페이드, 2×/4×·역재생, 오디오 출력 페이드와 keyframe opacity 병행은 미검증이다.

## 프레임 스텝 미리보기 동기화 실측 (2026-12-27 12:46~13:09 KST)

- **수정(fix-first)**: `PreviewMedia`의 `syncVideo()`가 재생/정지 구분 없이 `currentTime` 허용 오차 0.18s를 적용해, 정지 상태에서 Next/Previous frame(1/60s=0.0167s)을 눌러도 `<video>`가 10프레임 이상 누적되기 전까지 제자리에 머물렀다. 이제 forward playback에서만 0.18s drift tolerance를 쓰고 paused·frozen·reverse scrub에서는 0.002s tolerance로 즉시 seek해 foreground와 9:16 background `<video>`가 같은 프레임에 안착한다.
- **수정 전 재현**: production preview(`http://127.0.0.1:5932`, 1600×1000)에 실제 `fixtures/fit-square.mp4`(2.0s 320×320 H.264, blob·readyState 4)를 UI로 업로드하고 60fps 프로젝트에서 Next frame 6회를 실행. 타임코드는 `00:00.01/03/05/06/08/10`까지 진행했지만 main `currentTime`은 전부 **0.000**, Previous frame 2회(`00:00.08/06`)와 9:16 background도 **0.000**, 오류 0(`frame-step-before.json`).
- **수정 후**: 같은 6회 스텝에서 main이 **0.017 / 0.033 / 0.050 / 0.067 / 0.083 / 0.100s**로 즉시 추종하고, Previous 2회는 **0.083 / 0.067s**, 9:16 전환 후 Next frame에서 main/bg 모두 **0.067 → 0.083s**, readyState 4, JS/콘솔 오류 **0**(`frame-step-summary.json`, `frame-step-evidence.log`).
- **회귀 방지**: 계약 테스트 `E3: paused frame stepping seeks the preview video immediately` 추가(60fps step이 0.002s 초과·0.18s 미만임과 forward/scrub tolerance 분기, foreground·background `syncVideo` 호출 단언). `npm test` **85 passed / 0 failed**, `npm run build` 통과(index 454.08 kB / gzip 143.20 kB). stress 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0·오류 0**(io avg10 2.55, 타 대형 빌드 0, 순차 실행), fit 회귀도 contain 0.699 / cover 1.000·9:16 full/half 0.563·pass true(io avg10 6.13)(`frame-step-play.json`, `frame-step-fit-regression.json`).
- 한계(정직): 실제 60fps H.264 1개에서 paused Next 6회·Prev 2회와 9:16 배경 동기화를 실측했다. 2×/4×·역재생 연속 재생의 fps와 4K 소재 스크럽 지연은 미검증이다.

## 프리뷰 크로마키 실측 (2026-12-27 13:16~13:37 KST)

- **후속 갱신**: 2026-12-27 17:20~18:17 KST 경계에서 FFmpeg limited-range Euclidean 필터로 교체했다(아래 `프리뷰 크로마키 FFmpeg 정합 실측` 참조). 이 절의 13:37 수치는 초기 구현 이력이다.
- **수정(fix-first)**: Inspector의 Chroma key 토글은 `.has-key`와 `KEY` 배지만 추가하고 실제 `<video>`/`<img>`에는 키잉을 걸지 않아 초록 화면이 그대로 남았다. SVG `feColorMatrix`·`feComponentTransfer`·`feComposite`로 YUV 크로마 거리(|U-Ukey|+|V-Vkey|) 마스크를 계산해 `similarity`/`blend`와 같은 임계값으로 알파를 만들고, 미디어 요소에 `filter: url(#…)`를 적용했다. 9:16 배경 블러 복사본은 Rust 렌더처럼 키잉하지 않는다.
- **수정 전 재현**: production preview(`http://127.0.0.1:5932`, 1600×1000)에 실제 `fixtures/green.mp4`(640×360 H.264, 4.0s)와 `fixtures/green.png`를 업로드하고 Chroma key를 켰다. `mediaFilter`는 `none`, `KEY` 배지 1개만 생기고 스테이지 초록 비율은 **0.8069→0.8056**, non-dark 0.9973 그대로, 오류 0(`chroma-key-before.json`).
- **수정 후**: 영상은 `filter: url("#studio-chroma-…")` 적용 뒤 초록 비율 **0.8069→0.0000**, non-dark **0.9973→0.1931**(피사체 보존), 이미지도 **0.8066→0.0006**, non-dark **0.9973→0.1927**, OFF 재전환 시 각각 **0.8069/0.8066**로 복원, readyState 4, JS/콘솔 오류 **0**(`chroma-key-summary.json`, `chroma-key-image-summary.json`).
- **회귀 방지**: 계약 테스트 `E3: chroma key preview masks keyed pixels instead of only showing a badge` 추가(행렬·거리 마스크·`operator="in"`·미디어 filter 연결·배경 블러 비키잉 단언). `npm test` **86 passed / 0 failed**, `npm run build` 통과(index 456.02 kB / gzip 143.89 kB). stress 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0·오류 0**, fit 회귀 contain 0.699 / cover 1.000·9:16 full/half 0.563·pass true (`chroma-key-play.json`, `chroma-key-fit-regression.json`, `fixtures/clip_a.mp4`, `shuttle-rate-before.json`, `shuttle-rate-summary.json`, `shuttle-rate-evidence.log`, `shuttle-fps-summary.json`, `shuttle-fps-evidence.log`, `shuttle-rate-play.json`, `shuttle-rate-fit-regression.json`).
- 한계(정직): 실제 640×360 H.264 1개와 같은 프레임 PNG에서 기본 similarity 0.28/blend 0.08만 실측했다. 임의 키 색과 모든 similarity/blend 조합의 FFmpeg 픽셀 등가성, 4K·알파 영상, 다중 레이어·재생 중 FPS는 미검증이다.

## J/K/L 2×·4×·역재생 미리보기 실측 (2026-12-27 13:31~13:50 KST)

- **수정(fix-first)**: `PreviewMedia`의 `mediaRate`가 `clip.speed × playbackRate`를 4×에서 잘라 2× 클립×4× 셔틀(8×)·4××4×(16×)에서 셔틀 속도가 무시됐다. Chromium이 지원하는 16× 상한까지 계산하는 `previewMediaRate()`를 `model.ts`에 추가해 1×/2×/4× forward와 클립 2××셔틀 4×에서 `playbackRate`가 1/2/4/8로 맞게 설정되게 했다. 역재생은 Chromium이 음수 playbackRate를 지원하지 않아 0.002s tolerance의 seek 추종을 유지한다.
- **수정 전 재현**: production preview(`http://127.0.0.1:5932`, 1600×1000)에 실제 `fixtures/clip_a.mp4`(640×360, 30fps, 5.0s)를 업로드하고 J/K/L 셔틀을 실행. forward 4×에서 200ms 동안 `currentTime` setter 4회·readyState 1, 클립 2××셔틀 4×에서 요청 8×인데 `playbackRate`는 **4**, currentTime 보정 6회/200ms, 오류 0(`shuttle-rate-before.json`).
- **수정 후**: forward 1×/2×/4×의 `playbackRate`가 **1/2/4**, 4×에서 `currentTime` setter **0회**·readyState 4, source 오차 **-0.069s**. 클립 2××셔틀 4×는 `playbackRate` **8**(요청 8×), source 오차 **-0.122s**(디코더 보정 6회/200ms). 역재생 1×/2×/4×는 currentTime이 **-0.20/-0.40/-0.53s** 추종(오차 0.009/0.001/0.004s), forward 1×/2×/4×·reverse 1×/2×/4× 6모드 모두 **60.0fps·최대 16.8ms·>50ms 0**·오류 0(`shuttle-rate-summary.json`, `shuttle-fps-summary.json`).
- **회귀 방지**: 계약 테스트 `E3: shuttle rate multiplies with clip speed up to the browser 16x ceiling` 추가(1/2/4×·2×4×8×·4×4×16×·0.25×4×1× clamp, 미디어 rate 연결). `npm test` **87 passed / 0 failed**, `npm run build` 통과(index 456.07 kB / gzip 143.91 kB). stress 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0·오류 0**, fit 회귀 contain 0.699 / cover 1.000·9:16 full/half 0.563·pass true(`shuttle-rate-play.json`, `shuttle-rate-fit-regression.json`).
- 한계(정직): 실제 30fps 640×360 H.264 1개에서 1×/2×/4× forward·reverse와 클립 2××셔틀 4×(8×)를 실측했다. 4× 클립×4× 셔틀(16×)과 4K 소재 스크럽 프레임률, 다중 레이어 동시 셔틀은 미검증이다.

## 프리뷰 오디오 실제 재생 실측 (2026-12-27 14:30~14:53 KST)

- **수정(fix-first)**: `PreviewStage`는 시각 레이어만 마운트하고 `AudioMeter`는 `audioGainAt()` 값을 읽기만 해 `<audio>`/WebAudio 재생 요소가 전혀 없었다. `audioClipsAt()`의 mute/solo 결과에 fadeIn/Out·normalize·ducking(0.28)을 반영한 클립별 gain을 계산하는 `audioMixAt()`를 `model.ts`에 추가하고, `PreviewStage`가 활성 오디오/미디어 클립마다 `PreviewAudio`의 hidden `<audio>`를 마운트하도록 했다. forward 재생은 `previewMediaRate(clip.speed, playbackRate)`를 적용하고, paused/스크럽은 0.002s tolerance로 즉시 seek하며, Chromium이 음수 playbackRate를 거부하는 역재생은 pause 후 currentTime으로 추종한다. `asset.hasAudio === false`·`clip.volume <= 0`은 마운트하지 않는다.
- **수정 전 재현**: production preview(`http://127.0.0.1:5932`, 1600×1000)에 실제 `fixtures/music.wav`(8.0s)를 업로드해 타임라인에 추가. idle과 0.52s 재생 모두 `<audio>` **0개**, AudioMeter **100%**, JS/콘솔 오류 0(`audio-preview-before.json`).
- **수정 후**: idle `<audio>` 1개(duration 8.000s·readyState 4·volume 1.000·paused), forward 1×/2×/4×에서 `playbackRate` **1/2/4**·paused false, 플레이헤드/currentTime **0.43/0.385 → 0.95/0.928 → 1.98/1.951s**. 정지 시 paused true, 역재생 1×에서 currentTime이 **2.118→1.875s**(플레이헤드 2.11→1.87s)로 추종. paused seek **2.000s=2.000s**. 0.8s fadeIn/Out gain은 0.20/0.40/0.80/7.60/7.80s에서 **0.250/0.500/1.000/0.500/0.250**, `fixtures/voice.wav` 4.0s를 2.0s에 추가하고 Auto ducking을 켠 3.0s에서 music gain **0.280**·voice **1.000**·meter **128%**, 오류 0(`audio-preview-summary.json`).
- **회귀 방지**: 계약 테스트 `E3: preview audio mounts active clips with fades, ducking and shuttle rate` 추가(클립별 gain 0.5/1/0.5·ducking 0.28/1.0·`<audio>` 마운트·`previewMediaRate`·paused seek·volume 연결 단언). `npm test` **88 passed / 0 failed**, `npm run build` 통과(index 457.06 kB / gzip 144.24 kB). 6모드 셔틀 **60.0fps·최대 16.8ms·>50ms 0**, stress 64트랙 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0**, fit 회귀 contain 0.699 / cover 1.000·9:16 full/half 0.563·pass true, 오류 0(`audio-preview-play.json`, `audio-preview-stress.json`, `audio-preview-fit-regression.json`, `audio-preview-npm-test.log`, `audio-preview-npm-build.log`, `audio-duck-mute-npm-test.log`, `audio-duck-mute-npm-build.log`, `media-video-audio-npm-test.log`, `media-video-audio-npm-build.log`, `av-sync-npm-test.log`, `av-sync-npm-build.log`, `media-allowlist-npm-test.log`, `media-allowlist-npm-build.log`, `audio-gain-npm-test.log`, `audio-gain-npm-build.log`, `blur-grade-npm-test.log`, `blur-grade-npm-build.log`, `blur-grade-cargo-unit.log`, `blur-multilayer-npm-test.log`, `blur-multilayer-npm-build.log`).
- 한계(정직): 실제 48kHz stereo PCM WAV 8.0s/4.0s 2클립을 headless Chrome 159에서 실측했다. `<audio>.volume` 1 상한 때문에 preview의 클립 gain >1(volume 200%·normalize 112% 등)은 1로 clamp되며(최종 Rust 렌더는 원 gain 사용), MP3/AAC/OGG/FLAC·영상 내 오디오 트랙·3개 이상 동시 재생·실제 스피커/Bluetooth 지연·4× 초과 오디오 품질은 미검증이다.

## 미디어 허용목록 일치 실측 (2026-12-27 15:05~15:25 KST)

- **수정(fix-first)**: `STUDIO_MEDIA_EXTENSIONS`/`STUDIO_MEDIA_ACCEPT`가 `gif·bmp·oga·m4a·aac·flac`을 빠뜨려, 드래그&드롭(`assetKindForMime`)과 Rust `extension_kind()`가 받는 파일을 파일 피커와 OS 네이티브 필터가 걸러냈다. `media.ts`의 허용목록을 18종(video 5·image 6·audio 7)으로 맞추고 `STUDIO_MEDIA_ACCEPT`를 `STUDIO_MEDIA_EXTENSIONS`에서 파생해 피커·네이티브 필터·`<input accept>`가 같은 목록을 쓰게 했다.
- **수정 전 재현**: production preview(`http://127.0.0.1:5932`, 1600×1000)의 `<input type=file>` `accept`에 `.gif/.bmp/.oga/.m4a/.aac/.flac` **6종 누락**(`media-allowlist-before.json`).
- **수정 후**: `accept`가 18개 확장자 + `video/*,image/*,audio/*`, 누락 **0**. 실제 `fixtures/music.wav`·`green.png`에서 ffmpeg로 만든 `music.m4a`(2.063s)·`music.aac`·`music.flac`·`music.ogg`·`music.oga`(각 2.000s)·`green.gif`·`green.bmp`(640×360)를 UI로 업로드해 자산 **7개**(audio 5·image 2), 타임라인 마운트 후 오디오 5개 모두 **readyState 4**, 이미지 2개 **complete·naturalWidth 640×360**. 650ms 재생 시 5개 오디오 `currentTime` **0.655s**(플레이헤드 0.70s)·paused false, 오류 0(`media-allowlist-summary.json`).
- **회귀 방지**: 계약 테스트 `media bin accepts universal video/image/audio formats via picker and drag&drop`를 18종으로 확장해 `STUDIO_MEDIA_EXTENSIONS`와 `assetKindForMime`·Rust 허용목록·`accept` 파생을 교차 단언. `npm test` **88 passed / 0 failed**, `npm run build` 통과(index 457.07 kB / gzip 144.22 kB), stress 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0·오류 0**, fit 회귀 contain 0.699 / cover 1.000·9:16 full/half 0.563·pass true(`media-allowlist-npm-test.log`, `media-allowlist-npm-build.log`, `play-cull-summary.json`, `chroma-key-fit-regression.json`).
- 한계(정직): 실측은 브라우저 mock 파일 입력 경로다. Tauri OS 다이얼로그 필터는 같은 배열을 쓰도록 계약 테스트로만 확인했다. `avi·ts·flv`는 Rust 네이티브 경로에서만 허용되고 브라우저 피커에는 넣지 않았다(Chromium `<video>`가 디코딩하지 못하므로).

## 프리뷰 오디오 gain >1 실측 (2026-12-27 15:35~15:55 KST)

- **수정(fix-first)**: `PreviewAudio`가 mix gain을 `HTMLAudioElement.volume = min(1, gain)`에 대입해, Inspector 볼륨 200%·normalize·중첩 클립처럼 1을 넘는 gain이 preview에서 1로 clamp됐다(Rust 렌더는 원 gain 사용). `PreviewAudio`가 공용 `AudioContext`에 요소별 `MediaElementAudioSourceNode`(WeakMap으로 StrictMode 재마운트 대응)와 `GainNode`를 연결해 실제 gain을 적용하고 `<audio>.volume`은 1로 유지하도록 했다. `data-audio-gain`도 clamp 전 gain을 노출하며, WebAudio 생성 실패 시 기존 volume 경로로 폴백한다.
- **수정 전 재현**: production preview(`http://127.0.0.1:5932`, 1600×1000)에 실제 0.25 진폭 48kHz 1kHz 사인 4.0s WAV를 업로드하고 Inspector Volume을 200%로 설정. `data-audio-gain` **1.000**, `<audio>.volume` 1, GainNode **0개**, AudioMeter 200%로 gain이 1에서 잘렸다(`audio-gain-before.json`).
- **수정 후**: 재생 중 Volume 0.5/1/2에서 GainNode gain **0.5/1/2**·`data-audio-gain` **0.500/1.000/2.000**·`<audio>.volume` 1, GainNode에 연결한 AnalyserNode 시간영역 peak **0.125/0.250/0.500**(기준 진폭 0.25의 정확히 0.5×·1×·2×), AudioMeter 50/100/200%, AudioContext running·readyState 4·paused false·오류 0(`audio-gain-summary.json`).
- **회귀 방지**: 계약 테스트 `E3: preview audio mounts active clips with fades, ducking and shuttle rate`에 mix gain 2 보존 단언과 `createMediaElementSource`·`createGain`·GainNode 적용·volume 1·volume 폴백·`ctx.resume()`·`data-audio-gain` 단언을 추가. `npm test` **88 passed / 0 failed**, `npm run build` 통과(index 457.86 kB / gzip 144.55 kB). 이전 오디오 실측 재실행: 재생 1×/2×/4× `playbackRate` **1/2/4**, fade gain **0.250/0.500/1.000/0.500/0.250**, ducking **0.280/1.000**·meter 128%, 오류 0(`audio-gain-audio-regression.json`). stress 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0·오류 0**, fit 회귀 contain 0.699 / cover 1.000·9:16 0.563·pass true(`play-cull-summary.json`, `chroma-key-fit-regression.json`).
- 한계(정직): 실측은 0.25 진폭 사인 1클립·gain 0.5/1/2와 headless Chrome 159다. gain 2에서도 진폭이 0.5로 1.0 미만이라 하드 클리핑·리미터 동작은 실측하지 않았고, 다중 동시 재생·실제 스피커 지연·Tauri WebKitGTK의 WebAudio 동작은 미검증이다.

## Shorts 배경 블러 색보정 일치 실측 (2026-12-27 15:55~16:20 KST)

- **수정(fix-first)**: preview `.studio-layer-bg`는 `blur(24px) saturate(1.15)`인데 Rust export 배경 레이어는 `boxblur=24:2,eq=brightness=-0.10:saturation=1.06`으로 색보정이 달라 Shorts/Reels 미리보기와 결과물의 배경 색이 어긋났다. export 체인을 `boxblur=24:2,eq=saturation=1.15`으로 맞춰 preview CSS와 같은 blur 반경·채도·alpha 0.82를 쓰게 했다.
- **수정 전 재현**: production preview(`http://127.0.0.1:5932`, 1600×1000)에서 실제 64×64 단색 PNG 4종(40,180,90 / 200,60,140 / 30,90,220 / 230,200,60)을 업로드해 9:16 배경 블러 레이어를 마운트하고, preview CSS 필터 픽셀(레이어 opacity 1 스냅샷)과 Rust 체인을 실제 FFmpeg 7.1.5로 실행한 RGBA 픽셀을 비교. 채널 평균 Δ **33.58**, 최대 **47**(`blur-grade-before.json`).
- **수정 후**: 같은 4색에서 채널 평균 Δ **2.42**, 최대 **6** (RGB CSS vs YUV `eq` 변환 반올림 잔차). preview computed filter `blur(24px) saturate(1.15)`·opacity **0.82**, FFmpeg 출력 alpha **209/255(0.82)**, FFmpeg `boxblur=24:2` vs CSS `blur(24px)` 엣지 프로파일 실측 평균 Δ **2.46/255**(최대 6)로 blur 커널 차이는 소폭 유지, 오류 0(`blur-grade-summary.json`).
- **회귀 방지**: 계약 테스트 `E3: shorts background blur mirrors media transport and clip fades`에 CSS `filter: blur(24px) saturate(1.15)`·Rust `boxblur=24:2,eq=saturation=1.15,format=rgba,colorchannelmixer=aa=0.8200` 일치와 구 체인(`brightness=-0.10:saturation=1.06`) 부재 단언 추가, Rust `studio::tests` 멀티트랙 plan 단언에 `eq=saturation=1.15` 추가. `cargo test studio::tests` **10 passed / 0 failed / 6 ignored**, `npm test` **88 passed / 0 failed**, `npm run build` 통과(index 457.86 kB / gzip 144.55 kB), stress 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0·오류 0**, fit 회귀 contain 0.699 / cover 1.000·pass true(`blur-grade-cargo-unit.log`, `blur-grade-npm-test.log`, `blur-grade-npm-build.log`, `play-cull-summary.json`, `chroma-key-fit-regression.json`).
- 한계(정직): 정적 단색 4종·headless Chrome 159·9:16 1클립에서 필터 색·alpha만 픽셀로 비교했다. CSS Gaussian `blur(24px)`와 FFmpeg `boxblur=24:2` 커널은 여전히 미세하게 다르고(엣지 평균 Δ 2.46), 동영상·키프레임·다중 레이어·4K 렌더 시간은 미검증이다.

## Shorts 배경 블러 다중 레이어·동영상 실측 (2026-12-27 16:31~16:55 KST)

- **수정(fix-first)**: preview는 `.studio-layer-bg { z-index: 0 }`·`.studio-preview-layer { z-index: 1 }`로 모든 배경을 모든 전경 아래에 묶어, 클립별 `bg→fg` 순서로 canvas를 덮어쓰는 Rust export와 다중 레이어에서 달랐다(상위 클립의 blur 배경이 하위 클립 전경을 덮지 못함). 두 z-index를 제거해 DOM 순서(클립별 bg→fg)로 쌓이게 하여 Rust overlay 순서와 맞췄다.
- **수정 전 재현**: 9:16 프로젝트에 하단 트랙 = `solid-1`(초록, Frame fit Cover)·상단 트랙 = `solid-2`(마젠타, Contain, 9:16 프리셋 blur) 2클립을 UI 드래그&드롭으로 배치. 상단 클립 fg 밖 밴드 픽셀이 preview **40,180,90**(하위 초록 fg) vs Rust 체인 FFmpeg 합성 **181,75,132**(Δ 141/105/42, 최대 141, `blur-multilayer-before.json`).
- **수정 후**: 같은 2클립에서 preview **184,78,136** vs FFmpeg **181,75,132**(Δ 3/3/4, 최대 4). 상단 클립을 실제 H.264 `solid-video.mp4`(160×90·2s·마젠타)로 바꾼 동영상 케이스는 preview **184,78,135** vs FFmpeg **179,73,130**(Δ 5/5/5, 최대 5, H.264 YUV 변환 잔차). 레이어 순서 `bg(0.82)·fg·bg(0.82)·fg`, z-index **auto**, 오류 0(`blur-multilayer-summary.json`, `blur-multilayer-video-summary.json`).
- **회귀 방지**: 계약 테스트에 `.studio-layer-bg`·`.studio-preview-layer` z-index 부재와 preview 소스의 bg→fg 선언 순서 단언 추가. `npm test` **88 passed / 0 failed**, `npm run build` 통과(index 457.86 kB / gzip 144.55 kB), 단일 클립 배경 색보정 재측정 Δ 평균 **2.42**·최대 **6** 유지, stress 재생 **60.0fps 3/3회·레이어 1·최대 16.8ms·>50ms 0·오류 0**, fit 회귀 contain 0.699 / cover 1.000·pass true(`blur-multilayer-npm-test.log`, `blur-multilayer-npm-build.log`, `blur-grade-summary.json`, `play-cull-summary.json`, `chroma-key-fit-regression.json`).
- 한계(정직): 2클립 정지 프레임(이미지·2s H.264)에서만 픽셀을 비교했다. 3개 이상 레이어·키프레임 transform/opacity가 겹치는 blur 배경·긴 동영상의 재생 중 색보정·블렌드 모드 조합은 미검증이다.

## 프리뷰 크로마키 FFmpeg 정합 실측 (2026-12-27 17:20~18:17 KST)

- **수정(fix-first)**: 기존 프리뷰는 full-range 계열 행렬 + Manhattan 거리(|dU|+|dV|) + 33샘플 ramp라 Rust/FFmpeg `chromakey`와 수학적으로 달랐고, `blend`도 UI에서 편집할 수 없었다. 공용 `launcher/src/studio/chroma.ts`에 FFmpeg 7.1 `vf_chromakey.c`의 fixed-point `RGB_TO_U/RGB_TO_V` 키 UV, limited-range BT.601 UV, 픽셀별 유클리드 거리 `sqrt((dU²+dV²)/(2·255²))`, 3×3 이웃 평균, `(거리−similarity)/blend` ramp를 옮겼다. SVG 필터는 `feColorMatrix→square table→sum→sqrt→Gaussian(stdDeviation=1)→linear ramp→alpha mask→in`으로 교체하고 Inspector에 `Edge blend` 슬라이더를 추가했다.
- **FFmpeg 정합(96×96 RGB 그리드, 5조합)**: 평균 Δ(0–255) **6.83/4.78/6.66/3.77/1.50**(#00FF00 0.28/0.08, #0000FF 0.20/0.12, #FF00FF 0.35/0.05, #00FFFF 0.40/0.20, #00FF00 0.15/0.02), 기존 **56.37/28.04/93.00/143.59/2.94**; 최대 Δ **101/67/150/33/218**(기존 255×5), within-4 **0.753/0.746/0.824/0.619/0.985**(기존 0.642/0.730/0.540/0.117/0.982). 5개 조합 모두 평균 Δ가 감소했다.
- **실제 미디어**: 640×360 H.264 `green.mp4`와 같은 프레임 `green.png`에서 초록 비율 **0.8069→0.0000 / 0.8066→0.0000**, 피사체 non-dark **0.9973→0.1927 / 0.1921**, OFF 재전환 시 초록 비율 0.8069/0.8066 복원·readyState 4(영상)·오류 0. contain/cover 회귀 contain 0.699 / cover 1.000·pass true.
- **성능·회귀**: 새 페이지에서 실제 앱 Play 3회 **43.3/43.6/43.7fps**·최대 50–50.1ms·readyState 4·오류 0(Chrome 159 headless에서도 43.4/43.7/43.7fps로 재현). 같은 페이지 연속 5회(각 2s)에서는 **39.2/38.2/59.5/60.0/60.0fps**로 약 4초 뒤 60fps에 도달했다. 크로마키 없는 64트랙 stress 재생은 **60.0fps 3/3**·최대 16.8ms·>50ms 0·레이어 1·오류 0 유지. `npm test` **89 passed / 0 failed**(studio 계약 33개), `npm run build` 통과(index 458.60 kB / gzip 144.80 kB). Rust 무변경으로 cargo 재실행 없음(기존 112/0/14 ignored).
- **회귀 방지**: 기존 `E3: chroma key preview masks keyed pixels instead of only showing a badge` 테스트를 새 필터 구조·`Edge blend` UI에 맞게 갱신하고, FFmpeg limited-range Euclidean 행렬·129-entry square table·ramp 상수를 검증하는 `E3: chroma key preview matches FFmpeg limited-range Euclidean keying` 계약 테스트를 추가했다.
- 한계(정직): Chromium에서 `feConvolveMatrix`가 640×360 영상을 ~8fps로 떨어뜨려 3×3 평균을 `feGaussianBlur stdDeviation=1`로 근사했다. SVG 중간 채널 정밀도와 Gaussian 커널 차이로 그리드 최대 Δ 33~218이 남으며 FFmpeg과 픽셀 완전 등가는 아니다. 첫 크로마 재생은 워밍업 동안 38~44fps로 시작해 약 4초 뒤 60fps가 된다. 96×96 그리드 5조합·640×360 녹색 영상/이미지·16:9에서만 실측했고, 임의 키 색·전체 similarity/blend 조합·4K/알파 영상·다중 레이어·장시간 재생 안정성은 미검증이다.

## 프리뷰 오디오 무음·음소거 더킹 정합 실측 (2026-12-27 18:31~18:49 KST)

- **수정(fix-first)**: `audioMixAt()`은 활성 audio/media 클립만으로 `hasVoice`를 계산해 `clip.volume = 0`인 voice나 `asset.hasAudio = false`인 미디어도 bed를 28%로 ducking했다. Rust `build_audio_node`는 `asset.has_audio`가 거짓이거나 `clip.volume <= 0.0001`이면 믹스에서 제외하므로, preview도 같은 필터를 적용하도록 `audioMixAt`/`audioGainAt`에 `assets`를 전달하고 `PreviewStage`·`AudioMeter`가 같은 결과를 쓰게 했다.
- **수정 전 재현**: 실제 preview(1600×1000)에 0.25 진폭 4.0s FLAC·OGG·M4A(AAC)를 UI 업로드해 같은 시각에 배치하고 두 bed에 Auto ducking·bed-flac에 0.8s fadeIn/Out, M4A voice volume 0을 설정. voice `<audio>`는 마운트되지 않았는데도(2개) bed gain **0.175/0.280**·meter **46%**로 잘못 ducking됐고, 2×/4×에서도 gain **0.280/0.280**·meter 56%였다(`audio-duck-mute-before.json`).
- **수정 후**: 같은 타임라인에서 mute voice가 믹스와 voice 판정에서 제외돼 bed gain **0.625/1.000**·meter **163%**(0.50s, fadeIn 반영). 2×/4×에서 `playbackRate` **2/4**·readyState 4·currentTime **0.918/0.923s(타임라인 0.90s)**, **1.433/1.443s(1.38s)**로 추종하고 gain **1.000/1.000**·오류 0. voice volume을 1로 올리면 3개 압축 오디오가 동시에 readyState 4로 재생되며 bed **0.175/0.280**·voice **1.000**(meter 146%), GainNode 분석 peak **0.0700/0.0711/0.2557**로 정상 ducking을 유지했다(`audio-duck-mute-summary.json`).
- **회귀 방지**: `E3: preview ducking ignores muted and audio-less clips like the Rust mixer` 계약 테스트를 추가해 volume 0 voice·hasAudio false media가 믹스/ducking에서 빠지고, audible voice가 있으면 0.28 ducking이 유지되는지 검증했다. `npm test` **90 passed / 0 failed**, `npm run build` 통과(index 458.75 kB / gzip 144.84 kB), stress 64트랙 재생 **60.0fps 3/3·최대 16.8ms·>50ms 0·레이어 1·오류 0**(`audio-duck-mute-npm-test.log`, `audio-duck-mute-npm-build.log`, `audio-duck-mute-play.json`). Rust 무변경으로 cargo 재실행 없음.
- 한계(정직): 4.0s FLAC/OGG/M4A 3클립에서 0.50s pause·2×/4× forward·fade/ducking을 실측했다. 영상 내장 오디오 트랙, 압축 포맷 역재생 셔틀, 3개 초과 동시 재생, 실제 출력 장치 지연과 장시간 재생 안정성은 미검증이다.

## 프리뷰 영상 내장 오디오·무음 영상 판정 실측 (2026-12-27 19:16~19:47 KST)

- **수정(fix-first)**: `importBrowserFiles`가 모든 video에 `hasAudio: kind !== "image"`를 설정해 무음 H.264도 오디오 보유로 취급했다. 새 `launcher/src/studio/mediaProbe.ts`의 `mediaElementHasAudio()`가 Chromium `captureStream().getAudioTracks()`, Firefox `mozHasAudio`, Safari `audioTracks`로 실제 오디오 트랙 유무를 판정하고, 판정 불가 호스트만 보수적으로 true를 유지한다. `mediaElementMetadata`와 `importBrowserFiles`가 이 결과를 `StudioAsset.hasAudio`와 초기 clip volume에 반영해 `audioMixAt`의 필터와 연결했다.
- **수정 전 재현**: 실제 preview(1600×1000)에 `sine-bed-flac.flac`(Auto ducking)과 무음 `green.mp4`를 UI 업로드해 같은 시각에 배치하고 volume 1로 설정. `green`용 `<audio>`가 마운트되고 bed gain **0.280**·meter **128%**로 잘못 ducking됐다(오류 0, `media-video-audio-before.json`).
- **수정 후**: 같은 구성에서 `green`의 `<audio>` **0**, bed gain **1.000**·meter **100%**·green video readyState 4·오류 0. 반대로 H.264+AAC `clip_a.mp4`는 `<audio>` 1개(readyState 4·gain 1.000)·bed 0.280·meter 128%로 정상 ducking되고, 2×/4×에서 내장 오디오 `playbackRate` **2/4**·currentTime **1.487/2.124s**·분석 peak **0.1297**를 실측했다(같은 순간 video currentTime 1.397/1.966s, 영상 drift 허용 0.18s 내). 오류 0(`media-video-audio-summary.json`).
- **회귀 방지**: `E3: browser media import detects embedded audio tracks` 계약 테스트로 `mozHasAudio`·`audioTracks`·`captureStream` 유/무 트랙·미지원 호스트 폴백을 검증했다. `npm test` **91 passed / 0 failed**(studio 계약 35개), `npm run build` 통과(index 459.20 kB / gzip 144.98 kB), stress 64트랙 재생 **60.0fps 3/3·최대 16.8ms·>50ms 0·레이어 1·오류 0**(`media-video-audio-npm-test.log`, `media-video-audio-npm-build.log`, `media-video-audio-play.json`). Rust 무변경으로 cargo 재실행 없음.
- 한계(정직): `clip_a.mp4`(H.264+AAC)·무음 `green.mp4` 2케이스의 0.50s pause·2×/4× forward 실측이다. 4×에서 A/V currentTime 차이 0.158s가 남고(영상 0.18s drift 허용), 역재생·4개 이상 동시 재생·Tauri WebKitGTK의 `captureStream` 지원·장시간 재생은 미검증이다.

## 프리뷰 그래픽 9:16·키프레임/회전/블렌드·색보정 실측 (2026-12-27 20:01~20:47 KST)

- **수정(fix-first)**: Inspector Effects 탭은 text/sticker에도 Color grade 프리셋을 노출하고 프리뷰는 `.studio-preview-layer`의 `filter: previewFilter(clip)`로 이를 적용했지만, Rust `build_text_layer`는 `color_grade_chain`을 전혀 적용하지 않아 자막·스티커 색보정이 내보내기에서만 사라졌다. 미디어와 같은 `color_grade_chain(clip.color_preset)`을 rotate 뒤·setsar/fade/blend 앞에 적용해 RGBA 텍스트 레이어도 프리셋이 반영되게 수정했다.
- **실측 경로**: production preview(`http://127.0.0.1:5932/?studio=stress`, headless Chrome 159)에서 새 프로젝트 → 9:16 → Add caption(내용 `M`·140px·`#FFB000`) → Transform posX -0.25/posY 0.2/scale 1.15/rotation 24°/blend screen → 1.5s에서 Keyframe at playhead 후 중간 키프레임을 posX 0.25/scale 1.0/rotation -24°/opacity 0.6으로 편집 → Effects Mono. 이어 Add sticker(★·220px·blend lighten·posX 0.45/posY -0.4/scale 0.9/rotation -18°)에 Vivid. 이미지 열람 없이 스테이지 PNG 픽셀(RGB)과 computed style만 계산했다.
- **실측 결과**: 스테이지 **230.8×410.2(ratio 0.5625, shorts)**, `captionCount=1`·`stickerCount=1`·오류 0. 0.37s에서 scale **1.1266**·rotation **16.5°**·opacity **0.9375**·left 42.24%·top 58.31%(0.15625 ease-in-out 기대값 일치), 1.5s 중간 키프레임에서 **-24°·1.0·0.6**·left 60.22%·top 58.31%, 스티커 **-18°·0.9**·left 68.74%·top 32.64%, 자막·스티커 모두 스테이지 안(`insideStage=true`). blend는 `screen`/`lighten`, filter는 `grayscale(1) contrast(1.12)`/`saturate(1.45) contrast(1.12)`. 자막 텍스트 픽셀 채도 mean **124.3→7.78**(max 130→13, Mono), 스티커 **113.59→174.55**(max 135→198, Vivid)(`graphic-grade-preview-summary.json`).
- **내보내기 정합**: 프로덕션 `render_core` 실렌더(`real_multitrack_render_evidence`, 640×360@30, 20.47s, 765,621 B)가 만든 `outputs/evidence-multitrack.filter.txt`의 자막 체인에 `,hue=s=0,eq=contrast=1.12`가 `drawtext` 뒤·`setsar=1` 앞에 위치(픽스처 자막 `#FF4D4D`+Mono). 같은 프로덕션 자막 체인을 1.5s에서 A/B 렌더하면 색보정 제거(기존 동작) meanChroma **75.67**(max 116, `[117,41,48]`) → 수정 후 **0.00**(max 0, `[55,55,55]`), 프리뷰 Mono의 회색 전환과 일치(`graphic-grade-export-summary.json`).
- **회귀 방지**: Rust `graphic_color_presets_grade_captions_and_stickers_in_export`가 9:16 자막(Vivid·키프레임 회전·Screen)·스티커(Mono)·None을 각각 그래프로 만들어 grade 위치/부재를 단언하고, `fancy_evidence_project` 자막을 `#FF4D4D`+Mono로 바꿔 실렌더 증거를 남긴다. npm `E3: caption and sticker color presets apply in preview and FFmpeg text layers`가 프리뷰 filter 경로와 Rust 텍스트 체인을 단언. `npm test` **92 passed / 0 failed**, `npm run build` 통과(index 459.20 kB / gzip 144.98 kB), `cargo test studio::tests` **11 passed / 0 failed / 6 ignored**.
- 한계(정직): 이 절에서는 9:16·자막 1개·스티커 1개, 회전/이동/스케일/opacity 키프레임 1구간과 screen/lighten 블렌드를 실측했다. overlay/multiply와 긴 자막 줄바꿈은 아래 실측 절에서 다뤘고, 텍스트 스타일 프리셋 4종 전수·9:16 장시간 재생은 미검증이다.

## 긴 자막 자동 줄바꿈·overlay/multiply RGB 정합 실측 (2026-12-27 21:05~22:56 KST)

- **수정(fix-first)**: 프리뷰는 CSS `white-space: pre-wrap; overflow-wrap: anywhere`로 브라우저가 자막을 접고 FFmpeg `drawtext`는 자체 줄바꿈을 적용해 긴 한글/영문 자막의 줄 경계가 어긋났다. TS `wrapCaptionText(content, fontSize)`와 Rust `wrap_caption_text(content, font_size)`에 동일한 결정적 폭 계산(스테이지 82%, 좌우 패딩 0.48em, 한글/CJK·이모지 분리, 영문 단어 경계 우선, 수동 `\n` 보존, 긴 단어 강제 분리)을 구현해 프리뷰는 사전 줄바꿈된 텍스트를 `white-space: pre`로 렌더하고 FFmpeg는 같은 문자열을 `drawtext` textfile에 기록한다. `hhea/head`의 줄 높이를 읽어 자막에 CSS `line-height: 1.16`에 맞춘 `line_spacing`·`y_align=font`·수직 중앙 보정을 적용했다(스티커는 CSS `line-height: 1`에 맞춰 기존 단일행 중앙 정렬을 유지). 또 overlay/multiply가 기본 yuv420 overlay 경로를 타고 `full` 패드를 `alphaextract`와 `blend`가 중복 소비해 실렌더가 상단 이미지만 출력할 수 있던 버그를 고쳐 캔버스·캐리어·마스크를 `GBRAP`, overlay를 `format=gbrp`, `split=2`로 마스크/블렌드 분기, `maskedmerge=planes=15`로 알파 영역만 블렌드하고 캔버스를 blend 입력 #0으로 유지했다.
- **자막 실측**: production preview(`http://127.0.0.1:5932/?studio=stress`, headless Chrome 159)에서 48px 혼합 캡션 `Fullmoon Clip Studio 긴 한글 자막 자동 줄바꿈과 overlay multiply 블렌드 정합`이 기대한 2줄(`… overlay\nmultiply …`)과 정확히 일치(`previewMatchesExpected=true`). 16:9 스테이지 729.3×410.2에서 2줄 폭 **442/158px**, 레이어 비율 **0.8177**, font **18.182px**, line-height **21.092px**, 흰 픽셀 **4357**, bbox **[145,316,585,355]**, normalized centerX **0.5014**·centerY **0.8195**, 스테이지 내부 `true`. 9:16 스테이지 230.8×410.2에서 2줄 폭 **136/50px**, 레이어 비율 **0.8128**, 스테이지 내부 `true`, 오류 **0**(`caption-blend-preview-summary.json`). FFmpeg 실렌더 `caption_wrap_render_evidence`(640×360@30)는 같은 2줄 textfile을 그대로 쓰고(파일 일치), 흰 픽셀 **929**, bbox **[129,279,511,313]**, 줄 밴드 **[279,295]/[297,313]**, normalized left **0.2016**·right **0.8000**·centerX **0.5008**·centerY **0.8236**, 출력 **10,294 B**(`outputs/caption-wrap-summary.json`). 프리뷰↔FFmpeg 중심 잔차는 가로 **0.0006**·세로 **0.0041**(360p에서 약 1.5px)이다. 80자 한글 캡션(42px)은 TS/Rust 모두 **35/35/10 3줄**로 일치하고 `\r\n` 수동 줄바꿈도 보존한다.
- **블렌드 실측**: base `#336699` 위에 중앙 320×180만 불투명한 `#D08030` PNG(`topAlphaBox [160,90,320,180]`)를 올려 실제 `render_core`로 렌더했다. multiply 중심 RGB **FFmpeg [40,50,26] vs CSS [42,51,29] Δmax 3**, overlay 중심 **FFmpeg [81,100,89] vs CSS [83,102,89] Δmax 2**; 알파 박스 밖 (10,10)은 두 모드 모두 **[51,102,153] Δ0**으로 마스크 밖 블렌드가 새지 않았다(`outputs/blend-rgb-summary.json`). 프리뷰 실픽셀은 multiply **[42,51,29]**, overlay **[83,102,90]**, 오류 0이며 프리뷰↔FFmpeg Δmax는 각각 **3/2**다. `real_multitrack_render_evidence`는 4.8s·640×360@30을 **18.37s**에 **624,947 B**로 렌더하고 필터그래프에 `format=gbrap`, `overlay=format=gbrp`, `split=2`, `c0_mode=multiply`, `c0_mode=overlay`, `maskedmerge=planes=15`와 긴 자막 textfile 일치를 확인했으며 원본 해시는 변하지 않았다(`outputs/multitrack-summary.json`).
- **회귀 방지**: Rust `long_captions_wrap_identically_to_preview_and_use_rgb_blends`(줄바꿈·GBRAP·split·blend 피연산자 순서), `caption_wrap_render_evidence`, `rgb_blend_render_evidence`(알파 마스크 밖 Δ 검증 포함), `real_multitrack_render_evidence`(Overlay+Multiply+긴 자막), npm `E3: long Korean and English captions wrap identically in preview and FFmpeg`·`E3: overlay and multiply blends keep RGB operands aligned with CSS`. `npm test` **94 passed / 0 failed**(studio 계약 38개), `npm run build` 통과(index 460.84 kB / gzip 145.73 kB), `cargo test studio::tests` **12 passed / 0 failed / 8 ignored**.
- 한계(정직): 줄바꿈 폭은 글자별 thousandths-of-em 휴리스틱으로 폰트 셰이핑·커닝·굵기별 실제 advance를 반영하지 않아 필요보다 일찍 접힐 수 있다(실측은 48px 혼합 2줄·42px 한글 80자 3줄). 이모지 ZWJ/변형 선택자, RTL/아랍어/태국어, 임의 폰트, 3줄 이상, 4K·60fps, 실사 H.264 동영상의 블렌드·다중 반투명 블렌드 레이어·WebKitGTK/Windows/macOS는 미검증이다. H.264 4:2:0 압축으로 블렌드 RGB에 Δ 2~3 반올림 잔차가 남는다.

## 프리뷰 내장 오디오 A/V 동기 실측 (2026-12-28 00:00~00:12 KST)

- **수정(fix-first)**: 영상 내장 오디오는 오클루전 컬링 중에도 재생되도록 `<video muted>`와 별도 `<audio data-studio-audio>`로 마운트되는데, 영상은 0.18s 허용오차로 타임라인 target만 추종해 2×→4× 전환 누적 드리프트가 A/V currentTime **0.196s**까지 벌어졌다. `StudioPreview.tsx`의 `syncVideo`가 전방 재생 중 같은 클립의 `<audio>` currentTime을 기준 시계로 사용하고(타임라인 target과 0.5s 이상 벌어지면 target으로 폴백), 0.12s 초과 드리프트는 350ms 쿨다운 seek·1s 초과 점프는 즉시 seek, 그 이하는 재생률 gain 4·±0.25× 제한으로 추종하도록 수정했다. 정지 스크럽/프레임 스텝 0.002s 즉시 seek와 무음 영상 0.18s 경로는 유지했다.
- **수정 전 재현**: 실제 5.0s H.264+AAC `clip_a.mp4`를 UI 업로드해 0.50s에서 1×→2×→4× 재생. 4×에서 video **1.966s**·audio **2.124s**(차이 **0.158s**), 별도 220ms rAF 추적에서는 최대 **0.196s**였다(`media-video-audio-summary.json`, `av-sync-before.json`).
- **수정 후**: 같은 소재로 1×/2×/4× 각 220ms를 3회 추적해 4× A/V `|video-audio|` 최대 **0.076/0.087/0.094s**(1× **0.052~0.059s**, 2× **0.015~0.037s**), 영상 currentTime seek **0/0/0회**, 오류 0. 4× video playbackRate는 **3.79~4.14×**로 audio 4×를 추종했다(`av-sync-summary-{1,2,3}.json`). 기존 bed+ducking 시나리오에서도 무음 `green.mp4` audio 요소 **0**/bed gain **1.000**, `clip_a.mp4` audio 요소 2개·clip gain **1.000**·bed **0.280**·peak **0.1297**가 유지되고 4× A/V 차이는 **0.158→0.070s**로 줄었다(`av-sync-video-audio-summary.json`).
- **회귀 방지**: npm `E3: embedded preview video follows its paired audio clock during shuttle` 계약 테스트를 추가해 paired audio 조회·0.5s target 폴백·0.12s seek/350ms 쿨다운/±0.25 rate nudge·정지 0.002s 경로를 단언. `npm test` **95 passed / 0 failed**(studio 계약 39개), `npm run build` 통과(index 461.53 kB / gzip 146.10 kB), stress 64트랙 재생 **60.0/59.6/60.0fps**(최대 16.8/33.4/16.8ms, >50ms 0, 레이어 1, 오류 0, `av-sync-play.json`). Rust 무변경으로 cargo 재실행 없음.
- 한계(정직): A/V 값은 미디어 요소의 `currentTime` 비교이며 실제 화면 표시 프레임·오디오 출력 장치 지연은 측정하지 않았다. 5.0s `clip_a.mp4` 1개·1×/2×/4× 전방 재생 3회만 검증했고, 역재생·16×·장시간 재생·다중 내장 오디오·Tauri WebKitGTK는 미검증이다. 4× rAF 프레임 수는 13~15/220ms로 한 회차 33.4ms 프레임 1개가 관측됐다.

## Shorts 배경 블러 지오메트리·블러 정합 실측 (2026-12-28 00:16~01:00 KST)

- **수정(fix-first)**: preview `.studio-layer-bg`는 `inset: -8%`(1.16×)에 `transform: scale(1.08)`을 더해 실제 **1.2528× 중앙 확대**로 크롭됐고, `filter: blur(24px)`가 230px 남짓한 9:16 스테이지의 고정 CSS px이라 프레임 대비 blur 반경이 export(`scale=W:H:force_original_aspect_ratio=increase,crop`, `boxblur=24:2` = 1.0×, 1080px 기준 σ/폭 1.85%)보다 **약 4.2배** 강했다. 단색 PNG 4종만 비교한 기존 검증으로는 드러나지 않던 비균일 콘텐츠(영상·패턴)의 체감 왜곡이다. preview blur를 `blur(calc(0.0185185 * min(100cqw, calc(100cqw / var(--stage-ratio, 1.7777778)))))`로 바꿔 스테이지 짧은 변에 비례시키고 중복 `transform: scale(1.08)`을 제거해 `inset: -8%`의 **1.16×** 크롭으로 정리했다. Rust `build_media_layer`는 `BG_BLUR_ZOOM=1.16`, `BG_BLUR_RADIUS_AT_1080=24.0`으로 `scale=round(W*1.16):round(H*1.16):force_original_aspect_ratio=increase,crop=W:H,boxblur=round(24*min(W,H)/1080):2`를 생성해 1080×1920에서는 기존 `boxblur=24:2`를 유지하고 720×1280 등 다른 해상도에서도 같은 비율을 유지한다.
- **수정 전 재현(비균일 16:9 1920×1080 120px 교대 스트라이프, 9:16)**: preview 배경 실제 zoom **1.2514**(박스 286.57×511.41 / inner 228.8×408.2)·`filter: blur(24px)`, export zoom **1.007**. 배경 전용 상단 밴드의 preview↔export 채널 평균 Δ **52.12**(최대 **114**), 정규화 스트라이프 주기 **0.4941 vs 0.3979**(zoom 추정 1.251 vs 1.007), 피크-투-피크 **90.3 vs 175.1**, σ/T **0.2229 vs 0.0528**, 좌/우 엣지 Δ **117/99**. 실제 H.264 `clip_a.mp4`(640×360, t=1.0s)에서도 평균 Δ **15.87**(최대 82).
- **수정 후**: 같은 스트라이프에서 computed filter **blur(4.23611px) saturate(1.15)**(inner 229px), 배경 박스 **265.34×473.53**·zoom **1.1587**, 상단 밴드 Δ 평균 **1.81**(최대 **7**). 정규화 주기 **0.4592 vs 0.4597**(zoom 추정 **1.162 vs 1.163**), 피크-투-피크 **176 vs 175.1**, σ/T **0.0415 vs 0.0456**, 상/좌/우 엣지 Δ **2/7/4**(스테이지 엣지 어두워짐 없음). 실제 H.264 `clip_a.mp4`@1.0s는 평균 Δ **0.48**(최대 **5**), 오류 0(`blur-geometry-after.json`, `blur-geometry-video-after.json`). 두 export 체인 모두 Rust `base`와 같이 `format=rgba` 후 `boxblur`를 적용해 실측했다(수정 전 preview CSS는 같은 하네스에서 DOM에 재적용해 동일 체인으로 재측정, 원본 pre-fix 캡처는 `blur-geometry-before-original.json`).
- **회귀 방지**: `studio-contract.test.ts`의 `E3: shorts background blur mirrors media transport and clip fades`에서 CSS 정규화 blur·`transform` 부재·Rust `BG_BLUR_ZOOM=1.16`/`BG_BLUR_RADIUS_AT_1080=24.0`/가변 스케일·`boxblur={}:2`를 단언하도록 갱신했고, Rust에 `background_blur_normalizes_zoom_and_radius_to_canvas`(1080×1920→1253×2227·24, 720×1280→835×1485·16, 1280×720→1485×835·16) 테스트를 추가했으며 멀티트랙 plan 기대값을 `boxblur=16:2`/`8:2`로 갱신했다. `npm test` **95 passed / 0 failed**, `npm run build` 통과(index 461.53 kB / gzip 146.10 kB), `cargo test studio::tests` **13 passed / 0 failed / 8 ignored**, stress 64트랙 재생 **60.0/60.0/60.0fps**(최대 16.8ms, >50ms 0, 레이어 1, 오류 0, `play-cull-summary.json`).
- 한계(정직): 실측은 9:16 1080×1920 고정 캔버스 1프레임(합성 스트라이프 PNG·640×360 H.264 정지 프레임)과 headless Chrome 159다. CSS Gaussian `blur(4.24px)`와 FFmpeg `boxblur=24:2`(2-pass box)는 σ를 맞췄지만 커널 모양이 달라 엣지 Δ 2~7이 남고, 720×1280 등 다른 캔버스 해상도의 실렌더 픽셀 비교·4K·재생 중 동영상 배경(frame별 변화)·3개 이상 레이어·역재생·WebKitGTK/Windows/macOS는 미검증이다.

## 알려진 한계 (정직)

- **GPU 인코더**: Linux Intel VA-API H.264만 실측했다(uncapped: SSIM 0.996168·5.6s vs CPU 2-pass 39.2s / capped 720p: SSIM 0.988005 / capped 1080p 25MB: SSIM 0.996800·15.9s vs 소프트웨어 2-pass 40.2s). NVENC/AMF/QSV/VideoToolbox와 VA-API HEVC/AV1는 미검증이며, 상한 GPU 경로는 단일 패스 VBR(재시도 1회)이고 초과 시에만 소프트웨어 2-pass로 폴백한다.
- **브라우저 프리뷰 소재**: 64트랙 성능 벤치는 mock placeholder로 측정했지만, fit 경계는 실제 320×320 H.264 MP4를 UI 파일 입력으로 업로드(`blob:`, `readyState=4`)해 브라우저 디코딩과 픽셀 경계를 실측했다. 실제 대용량 미디어의 프리뷰 디코딩/스크럽 성능과 알파/투명 영상은 여전히 미검증이며, FFmpeg 렌더 경로는 별도 실클립으로 검증했다.
- **프리뷰 그래픽**: 16:9 자막 2줄·좌측 정렬 1개와 ♥ 스티커 1개, 9:16 자막 1개·★ 스티커 1개를 키프레임(위치/스케일/회전/opacity)·screen/lighten 블렌드·Mono/Vivid 색보정까지 실측했다. 프리뷰 CSS filter와 Rust `color_grade_chain`을 text/sticker에도 적용해 색보정 프리셋 수출 누락을 수정했다(체인 A/B 채도 75.67→0.00). overlay/multiply RGB 정합과 긴 한글/영문 자막 자동 줄바꿈은 위 실측 절에서 다뤘다. 줄바꿈 폭은 결정적 휴리스틱이라 폰트 셰이핑/커닝을 반영하지 않으며, 이모지 ZWJ·RTL·임의 폰트·굵기 변화·3줄 이상·모든 텍스트 스타일 프리셋 조합·4K/장시간·동영상 다중 블렌드 레이어는 미검증이다.
- **프리뷰 크로마키**: FFmpeg limited-range Euclidean 거리·3×3 평균·similarity/blend ramp를 적용해 96×96 그리드 5조합에서 평균 Δ **6.83/4.78/6.66/3.77/1.50**(기존 56.37/28.04/93.00/143.59/2.94)로 줄였고, 실제 640×360 H.264/PNG에서 초록 비율 0.8069/0.8066→0.0000, non-dark 0.9973→0.1927/0.1921을 실측했다. 다만 3×3 평균은 `feConvolveMatrix`(~8fps) 대신 Gaussian `stdDeviation=1` 근사이고 SVG 중간 정밀도·커널 차이로 최대 Δ 33~218이 남는다. 첫 재생은 43fps 내외에서 시작해 약 4초 뒤 60fps가 되며, 임의 키 색·전체 파라미터 조합·4K/알파 영상·다중 레이어·장시간 FPS는 미검증이다.
- **프리뷰 페이드**: 실제 H.264·정지 이미지·자막·스티커에서 0.8s fadeIn/Out의 seek opacity를 실측했고 Inspector Effects 탭에서 모든 클립 종류가 편집할 수 있다. 재생 중 다중 페이드 레이어·2×/4×·역재생은 미검증이며, 오디오 페이드는 아래 오디오 항목에서 gain으로 실측했다.
- **프리뷰 오디오**: 실제 48kHz stereo PCM WAV 8.0s/4.0s 2클립에서 재생·1×/2×/4× 셔틀·정지/seek·fade gain·ducking을 실측했다. 클립 gain >1은 GainNode로 적용되며(실측 0.5/1/2→peak 0.125/0.250/0.500), FLAC/OGG/M4A(AAC) 3클립 동시 재생에서는 mute voice 제외·2×/4× rate·fade/ducking을 실측했다(수정 후 bed 0.625/1.000·unmute 0.175/0.280/1.000·peak 0.0700/0.0711/0.2557). 압축 포맷 역재생 셔틀, 3개 초과 동시 재생, 실제 출력 장치 지연은 미검증이다.
- **프리뷰 영상 내장 오디오**: 브라우저 import가 모든 video를 오디오 보유로 표기하던 문제를 `captureStream()`·`mozHasAudio`·`audioTracks` 트랙 판정으로 수정해 무음 `green.mp4`의 `<audio>` 마운트·0.28 ducking을 제거했다(bed 0.280→1.000·meter 128%→100%). 실제 H.264+AAC `clip_a.mp4`는 readyState 4·2×/4× rate 2/4·peak 0.1297로 재생됐다. 4× A/V currentTime 차이는 0.158~0.196s에서 2026-12-28 00:12 KST 절의 paired-audio 기준 동기화로 3회 **0.076/0.087/0.094s**·영상 seek 0으로 줄었다. 역재생·16×·장시간 재생·Tauri WebKitGTK·실제 출력 장치 지연은 미검증이다.
- **배경 블러**: 실제 H.264 1개·9:16에서 배경 비디오 시간/rate/play 동기화와 fade opacity를, 단색 PNG 4종에서 CSS/Rust 색보정·alpha를 실측했다(채널 평균 Δ 2.42·최대 6). 비균일 16:9 스트라이프와 `clip_a.mp4` 1프레임에서 preview↔FFmpeg 기하(1.16× 크롭)와 짧은 변 비례 blur를 맞춰 상단 밴드 Δ 52.12→1.81, H.264 Δ 15.87→0.48로 줄였다(위 절). CSS Gaussian과 `boxblur=24:2` 2-pass box 커널은 모양이 달라 엣지 Δ 2~7이 남고, 720×1280 실렌더·2×/4×·역재생·3개 이상 레이어·재생 중 동영상 배경 색보정·블렌드 조합·4K는 미검증이다.
- **프레임 스텝/스크럽**: 실제 60fps H.264에서 paused Next/Prev 스텝·9:16 배경 동기화를, 30fps H.264에서 1×/2×/4× forward·reverse 60fps 셔틀을 실측했다. 4× 클립×4× 셔틀(16×)과 4K 소재 스크럽 프레임률은 미검증이다.
- **재생 fps**: 64트랙·256클립 stress fixture에서 불투명 오클루전 컬링 후 play **60.0fps**(3/3회, >50ms 0프레임, 최대 16.8ms)를 실측했다. 다만 이 fixture는 상단 영상 트랙이 하위 트랙을 완전히 덮는 구성이라 컬링 효과가 크다. 반투명·블렌드·키프레임·부분 화면·알파 이미지/WebM·MOV·스테이지 비율이 다른 영상이 겹치는 장면은 컬링하지 않으므로 다수 레이어가 동시에 실제 디코딩되는 최악 조건은 미검증이다.
- **FFmpeg 실측 소재**: 4K60 0.75s~최장 30s(5s 합성 클립 반복)까지 합성 클립 기준이다. 실사 영상·수 분 이상 타임라인의 소요 시간·용량 수렴은 미검증.
- **플랫폼**: Linux만 실측했다. Windows/macOS 패키징·실행·OS 보안 저장소 연동은 미검증.
- **프로젝트 저장/복구**: 브라우저 실측은 mock localStorage 기반이며, Rust 프로젝트/복구 저장소는 단위 테스트(`project_recovery_list_delete_roundtrip`)로만 검증했다.
- **포트**: 타 레인이 5921을 점유 중이어서 이 레인은 dev 5931 / preview 5932를 사용했다. 마지막 실측 시 preview 5932 서버를 사용했다.

## 증거 경로 (`/mnt/ssd120/evidence/fullmoon-studio/`, 레포 밖)

- 테스트/빌드: `npm-test.log`, `npm-build.log`, `cargo-test-full.log`, `cargo-studio-unit.log`, `cargo-test-no-run.log`, `play-cull-npm-test.log`, `play-cull-npm-build.log`, `fit-npm-test.log`, `fit-npm-build.log`, `graphic-preview-npm-test.log`, `graphic-preview-npm-build.log`, `fade-preview-npm-test.log`, `fade-preview-npm-build.log`, `blur-preview-npm-test.log`, `blur-preview-npm-build.log`, `fade-visual-npm-test.log`, `fade-visual-npm-build.log`, `frame-step-npm-test.log`, `frame-step-npm-build.log`, `chroma-key-npm-test.log`, `chroma-key-npm-build.log`, `shuttle-rate-npm-test.log`, `shuttle-rate-npm-build.log`, `audio-preview-npm-test.log`, `audio-preview-npm-build.log`, `audio-duck-mute-npm-test.log`, `audio-duck-mute-npm-build.log`, `media-video-audio-npm-test.log`, `media-video-audio-npm-build.log`, `graphic-grade-npm-test.log`, `graphic-grade-npm-build.log`, `graphic-grade-cargo-unit.log`, `graphic-grade-cargo-render.log`
- VA-API 실측: `vaapi-harness/run.sh`, `vaapi-run.log`, `vaapi-cargo.log`, `vaapi-fallback-cargo.log`, `vaapi-capped-harness/run.sh`, `vaapi-capped-run.log`, `capped-cargo-unit.log`, `vaapi-hd-harness/run.sh`, `vaapi-hd-run.log`, `hd-cargo-unit.log`, `outputs/vaapi-*`
- FFmpeg 실측: `cargo-render-multitrack.log`, `cargo-render-presets.log`, `outputs/`(mp4·ffprobe.json·filter.txt·png), `fixtures/`, `preset-render-root/`, `render-root/`
- 시각/성능: `studio-evidence-summary.json`, `studio-evidence-prod.log`, `screenshots/*.png`(10장), `bench/studio-timeline-bench.json`, `bench/studio-contrast.json`, `play-cull-summary.json`, `play-cull-evidence.log`, `fit-preview-summary.json`, `fit-preview-evidence.log`, `fixtures/fit-square.mp4`, `graphic-preview-before.json`, `graphic-preview-summary.json`, `graphic-preview-evidence.log`, `graphic-preview-play.json`, `graphic-preview-fit-regression.json`, `fade-preview-before.json`, `fade-preview-summary.json`, `fade-preview-evidence.log`, `fade-preview-play.json`, `fade-preview-fit-regression.json`, `blur-preview-before.json`, `blur-preview-summary.json`, `blur-preview-evidence.log`, `blur-preview-play.json`, `blur-preview-fit-regression.json`, `fade-visual-before.json`, `fade-visual-summary.json`, `fade-visual-evidence.log`, `fade-visual-play.json`, `fade-visual-fit-regression.json`, `frame-step-before.json`, `frame-step-summary.json`, `frame-step-evidence.log`, `frame-step-play.json`, `frame-step-fit-regression.json`, `fixtures/green.mp4`, `fixtures/clip_a.mp4`, `fixtures/green.png`, `chroma-key-before.json`, `chroma-key-summary.json`, `chroma-key-image-summary.json`, `chroma-key-evidence.log`, `chroma-key-image-evidence.log`, `chroma-key-play.json`, `chroma-key-fit-regression.json`, `audio-preview-before.json`, `audio-preview-summary.json`, `audio-preview-play.json`, `audio-preview-stress.json`, `audio-preview-fit-regression.json`, `media-allowlist-before.json`, `media-allowlist-summary.json`, `audio-gain-before.json`, `audio-gain-summary.json`, `audio-gain-audio-regression.json`, `audio-duck-mute-before.json`, `audio-duck-mute-summary.json`, `audio-duck-mute-play.json`, `media-video-audio-before.json`, `media-video-audio-summary.json`, `media-video-audio-play.json`, `av-sync-before.json`, `av-sync-summary-{1,2,3}.json`, `av-sync-video-audio-summary.json`, `av-sync-play.json`, `av-sync-*.log`, `fixtures/sine025-4s.wav`, `fixtures/sine-bed-flac.flac`, `fixtures/sine-bed-ogg.ogg`, `fixtures/sine-voice-m4a.m4a`, `blur-grade-before.json`, `blur-grade-summary.json`, `fixtures/solid-{1..4}.png`, `blur-multilayer-before.json`, `blur-multilayer-summary.json`, `blur-multilayer-video-summary.json`, `fixtures/solid-video.mp4`, `fixtures/music.{m4a,aac,flac,ogg,oga}`, `fixtures/green.{gif,bmp}`
- 크로마키 정합: `chroma-parity-npm-test.log`, `chroma-parity-npm-build.log`, `chroma-key-parity-summary.json`, `chroma-parity-green-video.json`, `chroma-parity-green-image.json`, `chroma-key-play-summary.json`, `chroma-key-play-fast-summary.json`, `chroma-key-warm-summary.json`, `chroma-key-fit-regression.json`, `play-cull-summary.json`, `graphic-grade-preview-summary.json`, `graphic-grade-preview-run.log`, `graphic-grade-export-summary.json`, `graphic-grade-export-run.log`
- 자막 줄바꿈·RGB 블렌드 정합: `caption-blend-npm-test.log`, `caption-blend-npm-build.log`, `caption-blend-cargo-unit.log`, `caption-blend-cargo-caption.log`, `caption-blend-cargo-rgb.log`, `caption-blend-cargo-multitrack.log`, `caption-blend-preview-run.log`, `caption-blend-preview-summary.json`, `outputs/caption-wrap-summary.json`, `outputs/blend-rgb-summary.json`, `outputs/caption-wrap-parity.*`, `outputs/blend-*.mp4`, `fixtures/blend-base.png`, `fixtures/blend-top-alpha.png`, `caption-wrap-root/`, `render-root-blend-{multiply,overlay}/`
- 배경 블러 기하·블러 정합: `blur-geometry-before.json`, `blur-geometry-before-original.json`, `blur-geometry-after.json`, `blur-geometry-video-before.json`, `blur-geometry-video-after.json`, `blur-geometry-npm-test.log`, `blur-geometry-npm-build.log`, `blur-geometry-cargo-unit.log`, `fixtures/stripe-16x9.png`, `play-cull-summary.json`
- 실험/디버그: `experiments/` (증거 전용, 저장소에 포함하지 않음)
