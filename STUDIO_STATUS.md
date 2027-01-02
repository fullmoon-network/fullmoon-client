# Fullmoon Clip Studio (E1~E4) — 상태 · 실측 보고서

- 워크트리: `/mnt/ssd120/lane-fullmoon-studio` (symlink `/home/person/lane-workspaces/fullmoon-studio`)
- 브랜치: `feat/clips-studio` (base: `e8a6996`)
- 증거(레포 밖): `/mnt/ssd120/evidence/fullmoon-studio/`
- 빌드/스크래치(레포 밖): `CARGO_TARGET_DIR=/mnt/ssd240/build/cargo-target/fullmoon-studio`(직전 워밍 캐시를 시드해 전체 `cargo test` 실행), `FULLMOON_STUDIO_SCRATCH=/mnt/ssd120/build/fullmoon-studio/test-tmp`
- 최종 실측: 2026-12-27 05:53~2026-12-28 11:50 KST (Linux, FFmpeg 7.1.5, Node v22.16.0, Chrome headless shell 159.0.8154.112 / Playwright Chromium 1243, Intel Haswell iGPU VA-API)

## 요구사항 체크리스트 (모두 실측 통과 항목만 체크)

- [x] **E1 트랙/프로젝트/히스토리** — 5종 트랙(video·overlay·text·sticker·audio) 무제한 추가/삭제/재정렬/잠금/뮤트/솔로, 비파괴 JSON 저장·복원(정규화 포함), bounded Undo/Redo(미래 스택 초기화) — 계약 테스트 3개 통과
- [x] **E2 저사양 프리미티브** — LRU 캐시 상한, 프레임 캐시 키(preview scale)·inflight dedupe, 피크 캐시 상한, 480→720 프록시 비용 사다리, 트랙/클립/눈금 가상화, 프레임 미터, **React 상태 밖 60Hz 트랜스포트 클럭**, 불투명 프리뷰 레이어 오클루전 컬링 — 계약 테스트 5개 통과
- [x] **E3 Vegas식 조작 + 범용 효과** — `S` 분할(양쪽 비파괴, sourceStart 보존), 자기 스냅, 리플 삭제, 자동 크로스페이드, 마커, 키프레임 easing(linear/ease-in-out/끝점 유지), 원클릭 효과(속도 0.25~4×·프리즈·PiP·크로마키·블렌드·블러·컬러·오디오 노멀라이즈/더킹), mute/solo 필터와 플레이헤드 로컬 디코드 윈도우 — 계약 테스트 5개 통과
- [x] **프리뷰 contain/cover 프레임 맞춤** — 실제 320×320 H.264 MP4 업로드(blob, readyState 4) 후 16:9 스테이지 729×410·비디오 727×408, 중앙 non-dark **0.699(contain) → 1.000(cover)**, 9:16 full/half 비율 0.563, 오류 0 — 계약 단언 4개 추가
- [x] **프리뷰 자막·스티커 그래픽** — 실제 자막 2줄·좌측 정렬(42→15.91px, 75.6×44.5)과 ♥ 스티커(148→56.06px, 71.2×76.2)를 스테이지 729.3×410.2 안에 렌더, fallback 1/1→0/0·실제 그래픽 0/0→1/1, 자막 흰 픽셀 421/3,496·스티커 금색 1,326/5,544, 오류 0 — 계약 테스트 1개 추가
- [x] **프리뷰 그래픽 9:16·키프레임/회전/블렌드·색보정** — 9:16(230.8×410.2, 0.5625)에서 자막 #FFB000·스티커 ★의 키프레임(0.37s **16.5°/1.1266/0.9375**, 정점 **-24°/1.0/0.6**)·blend(screen/lighten)·stage 내부를 실측(오류 0). 자막 Mono 채도 **124.3→7.78**, 스티커 Vivid **113.59→174.55**를 확인하고, Rust `build_text_layer`가 `color_grade_chain`을 누락해 내보내기만 색보정을 잃던 버그를 수정(프로덕션 자막 체인 A/B 채도 **75.67→0.00**, max 116→0) — Rust 테스트 1개·npm 계약 1개 추가
- [x] **64트랙 수직 스크롤 병목 완화** — 오디오 행 waveform을 44개 `<i>`(행당 204노드)에서 단일 `<svg><path>`(행당 75노드)로 바꾸고 `laneLength` 공유·`FrameCache.peek`·`PeakCache.load` 중복제거·`onScroll` 가상 윈도 불변 bail-out·`memo(Icon)`을 적용해 8/64 트랙 DOM **1354→1096(-19%)**, 수직 스크롤 메인스레드 작업 **1762→1605ms(-9%)**·스타일 **378→325ms(-14%)**, 2× CPU 스로틀에서 **42.8→48.8fps**(>33ms 프레임 13.7→7.7/2.5s) — TS 계약 1개 추가
- [x] **자막·스티커 색보정 RGBA→YUV 손상·프리멀티플라이 제거** — FFmpeg `hue/eq/colorbalance`가 straight RGBA를 `yuva444p`로 자동 변환하며 알파(224→196)·휘도(텍스트 113→129, 박스 3→0)를 왜곡하고 `drawtext alpha=`가 페이드 중 글자색을 51까지 프리멀티플라이하던 문제를 커버리지 마스크(`alphaextract`+`alphamerge`)+`overlay=format=gbrp`+16-bit RGB `colorchannelmixer`/`lutrgb` 체인으로 수정; CSS Mono 기준 박스 `(3,3,3,224)`·텍스트 `(113,113,113,255)`·회색 배경 `(18,18,18)` 정확 일치, 페이드 0.5s 글자 51→113(대비 1.66→4.24), 프리뷰/내보내기 필터 순서 일치 — TS 계약 1개 갱신·Rust 단위 2개 추가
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
- [x] **프리뷰 연속 탐색 A/V 동기** — seeking audio를 시계에서 제외하고 timeline jump 시 350ms 쿨다운·in-flight seek를 즉시 대체하며, audio seek 중 재탐색을 막고 1×에서 최대 2× rate nudge와 mediaRate 비례 허용오차로 수렴; 실제 H.264+AAC `clip_a.mp4` 2.45→3.12s 120ms 연속 탐색 3회에서 음성→영상 seek **0.2/2.8/0.4ms**, `|v-a|>0.5s` **0/313**, 최종 A/V 차 **0/0.004/0.0008s**, 최종 target lag **0.064/0.078/0.067s**, 오류 0 — 계약 테스트 1개 강화(실제 결정 함수 검증)
- [x] **프리뷰 역재생 셔틀 실제 프레임 표시** — 역재생 중 매 rAF `currentTime` 재대입·4× signed rate jump 오인으로 in-flight seek가 취소돼 실제 표시 프레임이 0/2/1이던 문제를 signed rate jump 판정+`reverse` seek 병합+`onSeeked` 재동기로 수정; 실제 H.264+AAC 1×/2×/4× 역재생 1.5s에서 표시 프레임 **0/2/1→6/9/13**, seek **80/65/65→9/10/14**, 오류 0 — 계약 테스트 1개 추가
- [x] **Tauri WebKitGTK 프리뷰 오디오 경로** — WebKitGTK 2.54.3에서 `<audio>`를 `MediaElementAudioSourceNode`로 경유하면 `currentTime`이 1.3s 앞으로 점프한 뒤 2.042s에서 멈춰 A/V 동기가 붕괴(오디오 rate 0.25 고정·타임라인 0.06→0.36s·표시 프레임 3)하던 문제를 `webAudioRouteKeepsMediaClock()`으로 WebKitGTK에서 네이티브 `el.volume` 경로를 쓰도록 수정; 실제 UI 재생 2s에서 타임라인 **0.00→1.83s**·표시 프레임 **24**·A/V 최대 **0.124s**·오류 0 — 계약 테스트 1개 추가
- [x] **장시간 타임코드 60분 이상 표기** — 1시간(3600s) 이상 타임라인에서 트랜스포트 타임코드가 `/ 60:00.00`·`60:00.00`, 눈금 라벨이 `60:00`, 눈금 읽기가 `60:00.0`으로 표기되던 문제를 공용 `formatStudioTime()`(60분 미만 `MM:SS.f`, 60분 이상 `H:MM:SS.f`)으로 수정; 실측 `/ 60:00.00→1:00:00.00`, 눈금 `60:00→1:00:00`, 읽기 `60:00.0→1:00:00.0`, 1시간 미만 표기 동일·오류 0 — 계약 테스트 1개 추가
- [x] **장시간 클립·마커·Inspector 타임코드** — 1시간을 넘는 2시간 타임라인(클립 3600s·Start 3600s)에서 클립 aria-label `3600.00s–7200.00s`·선택 칩 `3600.00s`·Inspector 시작/끝 `3600.00s → 7200.00s`·스테이지 코너 `7200.00s`·마커 툴팁 `Marker 1 · 7200.00s`가 초 단위로 남던 문제를 `formatStudioTime(sec, "hundredths")`로 통일; 수정 후 `1:00:00.00–2:00:00.00`·`1:00:00.00 → 2:00:00.00`·`2:00:00.00`·`Marker 1 · 2:00:00.00`, 클립 길이 `3600.00s` 유지·오류 0 — 계약 테스트 1개 추가
- [x] **장시간 타임코드 반올림·자리올림** — `formatStudioTime()`이 `(sec % 1) * 100`을 `Math.floor`로 잘라 3599.99가 `59:59.98`, 3599.999가 `59:59.99`, 59.999가 `0:59.99`로 1/100초~1초 뒤처지던 문제를 표시 정밀도 스케일(`Math.round(sec * scale)`)로 먼저 반올림한 뒤 시/분/초/소수를 정수 분해하도록 수정; 실측 `59:59.98→59:59.99`, `59.99→1:00:00.00`, `0:59.99→1:00.00`, 길이 라벨 `3600.00s` 유지·오류 0 — 계약 테스트 1개 추가
- [x] **이모지 ZWJ·국기·스킨톤·키캡 캡션 줄바꿈** — `wrapCaptionText()`/`wrap_caption_text()`가 코드포인트 단위로 폭을 계산해 `👨‍👩‍👧‍👦`을 4×1200+3×920=7.56em로 과대 측정하고 줄 경계에서 시퀀스를 쪼개던 문제를 TS·Rust 동일 클러스터 규칙(ZWJ+이모지 체인·VS15/16·스킨톤·태그·키캡·국기 쌍, 1.2em)으로 수정; 실측 family40 9줄(ZWJ 분할)→2줄 [210,70]·173.6→44.5px, flag40 3→2줄, thumb31 3→2줄, tech31 3→2줄, 오류 0 — 계약 테스트 1개·Rust 단위 1개 추가
- [x] **오디오 더킹·노멀라이즈 프리뷰↔FFmpeg 정합** — Rust 내보내기가 `dynaudnorm`(소재 레벨에 따라 최대 +15 dB)·`sidechaincompress`(조용한 voice는 거의 더킹하지 않고, duck 그룹을 voice 길이에서 절단해 뒷부분을 무음으로 만듦)를 쓰던 것을 프리뷰 `clipAudioGain()`과 같은 결정적 계약(`0.28` 더킹·`1.12` normalize, 음성 타임라인 창 기반 `volume enable`)으로 통일; 실제 music.wav+voice.wav 렌더 duck 창 **-11.10 dB**(계약 -11.06)·normalize **+0.90 dB**(계약 +0.98)·post-voice 꼬리 -26.7 dB·오디오 길이 8.000s, 프리뷰 GainNode 0.2800/1.0000·0.3136/1.1200·0.1568, 오류 0 — 계약 테스트 1개·Rust 단위 1개 추가
- [x] **동적 레벨링·공용 소프트니 리미터 프리뷰↔FFmpeg 정합** — 고정 1.12× normalize를 공용 `StudioPeaks.peak` 기반 target 0.90·clamp 0.25~4.0(±12 dB)으로 교체하고, 프리뷰 master `GainNode→WaveShaperNode`(8001점·knee 0.92·ceiling 0.95)와 Rust `aeval` soft-knee 리미터를 같은 식으로 통일(`alimiter`/`sidechaincompress`/`dynaudnorm` 제거). 실제 WAV sine/music/voice 프리뷰 gain **3.600/4.320**·post-limiter peak **0.9500**·music duck **1.120**·tail **4.000**·오류 0, FFmpeg pre-AAC limiter peak **0.9500**·sine normalize pre-AAC **0.899975**·quiet-voice duck **-11.00 dB**·normalize **+12.04 dB**·오디오 길이 8.000/4.000s — TS 계약 테스트 1개 갱신·Rust 단위 1개/실렌더 1개 강화
- [x] **스테레오 per-channel peak normalize 정합** — `analyze_audio_peak`의 mono downmix와 브라우저 decoder의 L/R 평균을 제거하고 Rust `astats` Overall(최대 채널)·TS `peakAcrossChannels()`(채널별 최대)로 통일; 역위상 L=+0.35/R=-0.35 WAV에서 old mono peak `-inf`·gain **1.0** → per-channel peak **0.350017**·gain **2.5713**, preview GainNode **2.5713**·post-limiter **0.9000**·FFmpeg pre-AAC **0.899971**·오디오 4.000s·오류 0 — TS 계약 1개·Rust 실렌더 1개 강화
- [x] **AAC 헤드룸·디코드 true-peak 안전 마진** — normalize target 0.90→0.88, master limiter knee 0.92→0.88·ceiling 0.95→0.89를 TS/Rust 공용 계약과 UI 힌트에 반영하고, Rust 실렌더에 f32le sample-peak와 `ebur128=peak=true` true-peak 측정·`<0 dBFS` 단언을 추가; 실제 640×360@30 H.264/160k AAC 8케이스 최종 디코드 sample peak **-21.55~-0.51 dBFS**·true peak **-21.6~-0.5 dBFS**, sine limiter pre-AAC **0.8900**→decoded **-0.533 dBFS**·true peak **-0.5 dBFS**, anti-phase gain **2.514**·pre-AAC **0.8800**→decoded **-0.515 dBFS**·true peak **-0.5 dBFS**, preview gain **3.520/4.224/2.514**·post-limiter **0.8900/0.8800**·오류 0 — TS 계약 1개·Rust 실렌더 1개 강화
- [x] **고주파·노이즈 4× oversampling·AAC 안전성** — preview WaveShaper를 `STUDIO_LIMITER_OVERSAMPLE="4x"`로, Rust master limiter를 `aresample=192000,aeval=...,aresample=48000`으로 4× oversampling하고 납품 AAC에 `-aac_pns 0 -aac_tns 0`을 적용; 실제 640×360@30 H.264/160k AAC 10케이스에서 16kHz tone decoded sample **+1.20→-1.096 dBFS**·true **+2.0→+0.1 dBFS**, white noise sample **+3.29→+0.894 dBFS**·true **+3.3→+1.1 dBFS**, pre-AAC true peak tone 1.0→0.2·noise 2.6→0.6 dBFS, 기존 8케이스 **-21.51~-0.437 dBFS**·true **-21.5~-0.4 dBFS** 유지, preview tone/noise gain **4.000**·oversample **4x**·post-limiter **0.9582/0.9935**·오류 0 — TS 계약 1개·Rust 실렌더 1개 강화
- [x] **장시간 타임라인 눈금 가상화** — 1시간(3600s) 타임라인에서 눈금 span을 전량 마운트해 DOM 2682개·최대 확대 3603개가 렌더되고 스크롤/확대마다 재조정되던 문제를 `virtualRulerTicks(viewStart, viewEnd, tickStep, laneLength, 2)`로 보이는 구간만 렌더하도록 수정; 눈금 DOM **1802→18개**, 최대 확대 **3603→13개**, 확대→페인트 **210.6→35.6ms**, 오류 0 — 계약 단언 추가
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
- 한계(정직): 실제 30fps 640×360 H.264 1개에서 1×/2×/4× forward·reverse와 클립 2××셔틀 4×(8×)를 실측했다. 4× 클립×4× 셔틀(16×)은 2026-12-28 03:31 절에서 40.149s H.264로 표시 프레임까지 실측하고 타임라인 점프 오판을 수정했으며, 4K 소재 스크럽 프레임률·다중 레이어 동시 셔틀은 미검증이다.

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
- 한계(정직): 줄바꿈 폭은 글자별 thousandths-of-em 휴리스틱으로 폰트 셰이핑·커닝·굵기별 실제 advance를 반영하지 않아 필요보다 일찍 접힐 수 있다(실측은 48px 혼합 2줄·42px 한글 80자 3줄). 이모지 ZWJ/변형 선택자/스킨톤/국기/키캡은 2026-12-28 06:16 절에서 클러스터 단위로 고쳤고, RTL/아랍어/태국어·임의 폰트·굵기별 advance·실사 H.264 동영상의 블렌드·다중 반투명 블렌드 레이어·WebKitGTK/Windows/macOS는 미검증이다. H.264 4:2:0 압축으로 블렌드 RGB에 Δ 2~3 반올림 잔차가 남는다.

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

## 프리뷰 연속 탐색 A/V 동기 실측 (2026-12-28 01:01~02:08 KST)

- **수정(fix-first)**: `720beed`의 paired-audio 추종은 `<audio>.seeking` 중에도 `currentTime`이 요청 target으로 즉시 바뀐 값을 재생 시계로 사용했고, `PreviewAudio`는 재생 중 target이 매 프레임 전진하므로 0.08s만 벌어져도 `currentTime`을 다시 설정해 seek를 연쇄 재시작했다. 그 결과 120ms 간격 연속 눈금자 클릭(2.45→3.12s)에서 영상은 350ms 쿨다운에 막혀 약 238ms 늦게 보정됐고(verify-jar), 두 요소가 target에서 0.58~0.65s 뒤처진 채 1.25×로만 따라갔다. `launcher/src/studio/previewSync.ts`에 순수 sync 정책을 분리해 (1) seeking 또는 `readyState < 2`인 audio는 시계에서 제외, (2) target 변화가 wall-clock 예상 진행을 0.12s 넘게 벗어나면 timeline jump로 판정해 350ms 쿨다운과 진행 중 seek를 즉시 대체, (3) audio seek 중에는 target 전진으로 seek를 재시작하지 않음, (4) seek 완료 후 0.75s(mediaRate 비례) 이내 지연은 최대 +1× rate nudge(1×에서 2×)로 수렴하고, audio clock이 유효할 때는 쿨다운 seek 대신 rate로 추종하도록 했다. `StudioPreview.tsx`의 `syncVideo`/`syncAudio`가 이 결정 함수를 사용한다.
- **수정 전 재현**: verify-jar는 720beed에서 두 번째 음성→영상 시각 대입 간격 **238.5/237.4/240.7ms**, `|video-audio|>0.5s` **45/93**, 양쪽 탐색 종료 후에도 576.0–650.4ms 뒤처진 41표본을 분리했다. 이 워크트리 동일 조건 재현은 `seek-sync-before.json`에서 영상 exact-target seek **0/3**, `|v-a|` 최대 **0.824/0.815/0.730s**, `>0.5s` **38/223**이었다.
- **수정 후**: 실제 5.0s 640×360 H.264+AAC `clip_a.mp4`를 UI로 업로드해 1× 재생 중 2.45→3.12s를 120ms 간격으로 3회 클릭(2.2s 추적). 두 번째 음성→영상 seek 간격 **0.2/2.8/0.4ms**, `|v-a|>0.5s` **0/313**, 최대 A/V 차 **0.115/0.157/0.137s**(양쪽 seek 완료 후도 동일), seek 완료 표본 **80/85/101**, 양쪽 완료까지 **485.4/361.6/187.8ms**(탐색 디코드 지연), 최종 A/V 차 **0/0.004/0.0008s**, 최종 target lag **0.064/0.078/0.067s**, seek는 각 회차 audio/video 2.45·3.12 **4회뿐**(재탐색 0), 최종 playbackRate **1.00/1.06/1.02**(audio 1.00), 오류 0(`seek-sync-after.json`).
- **회귀 방지**: `E3: embedded preview video follows its paired audio clock during shuttle` 계약 테스트를 문자열 단언에서 `previewSync` 결정 함수의 실제 동작 검증으로 확장했다(normal 1×/4× 진행 vs timeline jump, 120ms 뒤 in-flight cooldown 대체, seeking audio 배제, 0.13s/0.36s lag rate 수렴과 0.88s 재탐색, audio clock 유효 시 쿨다운 seek 금지, slow catch-up 중 clock 유지, paused 0.002s step, 16× mediaRate 스케일). `npm test` **95 passed / 0 failed**, `npm run build` 통과(index **463.01 kB / gzip 146.55 kB**). 720beed 1×/2×/4× 회귀는 `seek-sync-av-regression.json`에서 A/V 최대 **0.055/0.030/0.054s**·영상 seek **0/0/0**·**60.1/60.0/60.0fps**, stress 64트랙은 **60.0fps 3/3**·최대 **16.8ms**·>50ms 0·레이어 1·오류 0(`seek-sync-play.json`). Rust 무변경으로 cargo 재실행 없음.
- 한계(정직): 5.0s `clip_a.mp4` 1개·1×·120ms 간격 2회 연속 탐색 3회만 실측했다. 탐색 디코드 지연이 큰 회차는 seek 완료 직후 target보다 최대 **0.534s** 뒤처졌고 2.2s 창에서 0.064~0.078s까지 수렴했다(중간 A/V 최대 0.157s). 4K·긴 GOP·다중 내장 오디오·역재생/16×·Tauri WebKitGTK·실제 출력 장치 지연은 미검증이다.


## 프리뷰 역재생 셔틀 실제 프레임 표시 실측 (2026-12-28 02:16~02:37 KST)

- **수정(fix-first)**: 기존 역재생은 `shouldPlay=false` 경로에서 `seeking` 여부와 무관하게 매 rAF `currentTime`을 다시 대입했고, `isPreviewTimelineJump()`도 양수 mediaRate만 가정해 4× 역재생의 정상 backward 진행을 timeline jump로 오인해 in-flight seek를 매 프레임 대체했다. Chromium은 음수 playbackRate를 지원하지 않으므로 seek-driven 역재생에서 진행 중 seek를 취소하면 디코더가 프레임을 표시하기 전에 새 seek가 시작되어 화면이 사실상 멈춘다. `isPreviewTimelineJump`에 signedMediaRate를 전달해 역방향 정상 진행을 jump와 분리하고, `previewVideoSyncDecision`/`previewAudioSyncDecision`에 `reverse`를 추가해 역재생 중에는 `!seeking`일 때만 다음 seek를 걸며 timeline jump(눈금자 클릭)만 in-flight seek를 즉시 대체하도록 했다. `onSeeked`에서 최신 target으로 재동기화해 seek 완료 프레임을 바로 이어 간다. paused frame step은 기존처럼 최신 요청이 in-flight seek를 대체한다.
- **수정 전 재현**: 실제 5.0s 640×360 H.264+AAC `clip_a.mp4`를 UI로 업로드하고 1×/2×/4× 역재생을 1.5s 추적했다. `requestVideoFrameCallback` 실제 표시 프레임은 **0/2/1**, currentTime setter는 video/audio 각 **80/65/65**회(초당 43~53회)로 폭주했고, currentTime 값만 목표를 따라가 실제 화면 프레임은 사실상 0이었다. 오류 0(`reverse-shuttle-before.json`).
- **수정 후**: 같은 조건에서 실제 표시 프레임 **6/9/13**, currentTime setter video/audio 각 **9/10/14**회, 최대 A/V 차 **0.333/0.533/0.867s**, 최대 target lag **0.348/0.563/0.935s**, 최종 A/V 차 **0.0167/0.0334/0s**, 오류 0(`reverse-shuttle-after.json`). 4× 역재생은 1.5s 추적 중 0s 경계에 도달했다. 1×/2×/4× 전방 회귀는 A/V 최대 **0.061/0.064/0.065s**·target lag **0.041/0.077/0.070s**·**60.0/58.0/60.0fps**, 오류 0(`reverse-shuttle-forward-regression.json`).
- **회귀 방지**: `E3: reverse shuttle coalesces seeks without losing timeline jumps` 계약 테스트를 추가해 signed rate -4/-16 정상 진행 vs 실제 backward jump, video/audio in-flight seek 유지, seek 완료 후 최신 target seek, reverse 중 timeline jump 즉시 대체, paused frame step의 in-flight 대체를 검증했다. `npm test` **96 passed / 0 failed**, `npm run build` 통과(index **463.21 kB / gzip 146.63 kB**). stress 64트랙 재생 **60.0/58.4/60.0fps**(최대 16.8/50.0/16.8ms, >50ms 0, 레이어 1, 오류 0, `reverse-shuttle-play.json`; 1회 50ms outlier로 58.4fps). Rust 무변경으로 cargo 재실행 없음.
- 한계(정직): 5.0s `clip_a.mp4`는 I 프레임이 0s 1개뿐인 150프레임 H.264라 역방향 seek마다 0s 키프레임부터 디코드해야 한다. Chromium 네이티브 역재생이 없으므로 1.5s 창에서 실제 표시 프레임은 6/9/13개(약 4/6/9fps)이고 최대 target lag 0.348/0.563/0.935s가 남는다. 역재생 중 오디오는 paused seek 추종이며 실제 역방향 음성 출력은 없다. 16×(클립 4××셔틀 4×)은 03:31 절에서 전방만 실측했고, 역재생 16×·장시간·4K·다중 내장 오디오·Tauri WebKitGTK는 미검증이다.

## Tauri WebKitGTK 프리뷰 오디오 동기 실측 (2026-12-28 02:46~03:05 KST)

- **수정(fix-first)**: Tauri 데스크톱 런타임인 WebKitGTK 2.54.3(WebKitWebDriver/MiniBrowser, UA `AppleWebKit/605.1.15 … Version/60.5 Safari/605.1.15`)에서 프리뷰 `<audio>`가 `MediaElementAudioSourceNode`(WebAudio gain 그래프)를 경유하면 `HTMLMediaElement.currentTime`이 재생 직후 약 1.3s 앞으로 점프한 뒤 2.042s에서 멈춘다. 앱은 그 값을 paired-audio 클록으로 쓰므로 WebKitGTK 재생이 붕괴했다(오디오 `playbackRate` 0.25 고정, 영상이 유령 클록을 추격, 타임라인 00:00.06→00:00.36, 표시 프레임 3). `launcher/src/studio/mediaProbe.ts`에 `webAudioRouteKeepsMediaClock()`을 추가해 WebKitGTK(Linux+AppleWebKit, Chromium 아님)에서는 MediaElementAudioSourceNode 경유를 건너뛰고 네이티브 `el.volume`(≤1) 경로를 쓰도록 `StudioPreview`의 그래프 useEffect를 조기 반환했다. Chromium·macOS Safari는 기존 GainNode 경로를 유지한다.
- **수정 전 재현(격리)**: 5.017s 640×360 VP8+Vorbis `clip_a_proxy.webm`(호스트 GStreamer에 H.264/AAC 디코더가 없어 WebM 프록시 사용)에서 같은 `<audio>`가 (a) 네이티브 재생 0→1.521s(1,520ms), (b) 제스처 중 생성한 AudioContext 그래프 경유 0→1.316s(300ms)→2.042s 정지(1,217ms 이후), (c) 페이지 로드 때 만든 suspended 컨텍스트 경유 1.316s 점프·2.532s(`webkit-webaudio-probe.json`).
- **수정 전 재현(앱)**: 실제 UI 업로드 → `clip_a_proxy.webm` 타임라인 추가 → `[data-studio-play]` 실클릭(WebDriver element click, 신뢰된 사용자 제스처) 후 2s 추적에서 타임라인 00:00.06→00:00.36, rAF 18회, 실제 표시 프레임 3, 오디오 `playbackRate` 0.25·`currentTime` 0.818(t=131ms), A/V 최대 차 0.688s·평균 0.312s, `currentTime` setter 호출 0회, 오류 0(`webkit-app-probe.json`, `webkit-app-instrument.json`).
- **수정 후**: 같은 조건 2.06s 추적에서 타임라인 00:00.00→00:01.83(0.89×), 실제 표시 프레임 **24**(≈11.7fps), 오디오 `playbackRate` 1.0 유지(0.25는 1표본 순간 보정), A/V 최대 차 **0.124s**·평균 **0.062s**·최종 v 1.767 / a 1.891, 오류 0(`webkit-app-probe-after.json`). 재생 중 rAF는 이 WebKitGTK/Xvfb 소프트웨어 렌더 환경에서 8.5~12fps이고 전송 루프 `dt` 0.1s 상한 때문에 타임라인이 0.89×로 진행한다.
- **회귀 방지**: `E3: WebKitGTK preview audio stays on the native element clock` 계약 테스트로 WebKitGTK UA false·Chromium/macOS Safari true·빈 UA true와 `StudioPreview` 조기 반환을 단언. `npm test` **97 passed / 0 failed**, `npm run build` 통과(index **463.42 kB / gzip 146.74 kB**). Chromium 159 회귀는 1×/2×/4× 전방 재생 **60.0/58.1/54.2fps**, A/V 최대 **0.056/0.052/0.070s**, 오류 0(`webkit-fix-chromium-forward.json`), gain>1 GainNode 경로는 0.5/1/2→peak **0.125/0.250/0.500**·nodes 1·ctx running·오류 0(`webkit-fix-chromium-gain.json`)로 유지됐다. Rust 무변경으로 cargo 재실행 없음.
- 한계(정직): 이 호스트의 GStreamer에는 H.264/AAC 디코더가 없어 WebKitGTK 실측은 VP8+Vorbis WebM 프록시 1개(640×360·5.017s)로만 했다(`webkit-capability-probe.json`, `webkit-media-probe.json`). WebKitGTK에서는 WebAudio 경로를 끄므로 gain>1(정규화 112%·볼륨 200%)은 1.0으로 클램프되고, Xvfb 소프트웨어 렌더로 rAF 8.5~12fps·타임라인 0.89×다. H.264/AAC 직접 디코딩·4K·다중 오디오·장시간·실제 사운드 장치 출력(호스트 PulseAudio 서버 없음)·WebKitGTK 번들 패키징은 미검증이다.

## 프리뷰 16× 셔틀 타임라인 점프 오판·실제 표시 프레임 실측 (2026-12-28 03:31~03:52 KST)

- **수정(fix-first)**: `isPreviewTimelineJump()`의 점프 허용오차가 소스 시간 0.12s 고정이라, 클립 4××셔틀 4×(16×)에서는 60Hz 한 프레임이 이미 0.267s를 움직여 정상 진행이 점프로 오판됐다. `onSeeked`/`onLoadedMetadata` 재동기화는 전송 틱 몇 ms 뒤에 들어와 `elapsed`는 작고 `delta`는 한 프레임분이라 `|delta-expected|`가 0.12s를 넘어 **매 재동기화마다 강제 seek**가 걸렸다(오디오 seek 폭주, 영상도 같은 판정 공유). 허용오차를 `max(0.12s, |signedMediaRate| × 0.05s)`로 미디어 rate에 비례시켜(16×에서 0.8s = 벽시계 0.05s) 한 프레임 지터를 흡수하면서도 실제 눈금자 클릭은 그대로 점프로 남게 했다(`launcher/src/studio/previewSync.ts`, `PREVIEW_TIMELINE_JUMP_RATE_SLACK = 0.05`). 1× 이하 허용오차는 0.12s로 종전과 동일하다.
- **실측 조건**: 5.0s 640×360@30 H.264+AAC `clip_a.mp4`를 8회 이어 붙인 40.149s `clip_a_40s.mp4`(3,236,910 B, 키프레임 5s 간격)를 UI로 업로드, Inspector Effects에서 클립 속도 4×를 고른 뒤 전방 셔틀 버튼 1/2/3회로 4×/8×/16×(소스 4×/8×/16×)을 만들어 1.5s씩 `requestVideoFrameCallback` 실제 표시 프레임·`currentTime` setter seek·A/V 차를 측정했다.
- **수정 전 재현(16×, 3회 연속)**: 오디오 seek **36/25/27회**(1.5s당), 영상 seek **10/8/12회**, 실제 표시 프레임 **12/29/13개**, A/V 최대 차 4.000/4.000/2.398 소스초, 최종 A/V 차 2.133/0.798/0s, 오류 0(`shuttle16-before-{1,2,3}.json`). 8×(rate 2) 오디오 seek 14/7/7회, 4×(rate 1) 7/7/2회.
- **수정 후(16×, 3회 연속)**: 오디오 seek **7/4/7회**(평균 29.3→6.0회), 영상 seek **8/9/7회**, 실제 표시 프레임 **27/32/30개**(평균 18.0→29.7개, 약 +65%), A/V 최대 차 3.734/7.781/0.581 소스초(16×에서 0.04~0.49s 벽시계), 최종 A/V 차 0.166/1.771/0s, 플레이헤드 이동 6.07/6.06/6.06s(기대 6.0s), 오류 0(`shuttle16-after-{1,2,3}.json`). 8× 오디오 seek 5/2/3회(전 14/7/7), 4× 3/2/3회(전 7/7/2).
- **회귀 방지**: `E3: 16x shuttle resyncs are not mistaken for timeline jumps` 계약 테스트 추가(16× 5ms 재동기 false·21ms 정상 프레임 false·역방향 -16 false·16× 눈금자 클릭 13.5s true·역방향 -16 뒤로 점프 true·1× 기준 false/true 유지·`PREVIEW_TIMELINE_JUMP_RATE_SLACK == 0.05`). `npm test` **98 passed / 0 failed**, `npm run build` 통과(index **463.45 kB / gzip 146.76 kB**). 같은 빌드에서 Chromium 1×/2×/4× 전방 회귀 2회차 `maxAv 0.042/0.057/0.222s`·seek 2/2/4·오류 0(`shuttle16-reg-forward.json`, `shuttle16-reg-forward2.json`), 역재생 `shuttle16-reg-reverse.json` 표시 프레임 3/6/5·seek 5/5·6/6·5/6·오류 0, 연속 탐색 `shuttle16-reg-seeksync.json` `|v-a|>0.5s` 4/137·최대 차 0.123/0.517/0.126s·오류 0. **공유 호스트 load 17·CPU 압력 avg10 75%(타 레인 Gradle 3개)** 상태에서 측정해 절대 fps는 직전 조용한 회차(60.0/58.1/54.2fps)보다 낮았다(46.5/30.0/50.3·42.6/58.0/42.0fps).
- 한계(정직): 16×는 요소 `playbackRate` 상한(16×)이 전송 속도와 같아 한 번 seek로 뒤처지면 스스로 따라잡을 수 없고, 5s 간격 키프레임 40.149s H.264에서 seek 완료가 200~300ms 걸려 A/V 최대 차가 0.04~0.49s(벽시계)까지 벌어졌다. 4K 소재·긴 타임라인·다중 내장 오디오·역재생 16×·다중 레이어 동시 셔틀·WebKitGTK 16×는 미검증이며, 위 A/B 수치는 CPU 경합이 큰 공유 호스트에서 3회씩 측정한 값이라 회차 분산이 크다.

## 장시간 타임라인 눈금 가상화 실측 (2026-12-28 04:01~04:20 KST)

- **수정(fix-first)**: `StudioTimeline`은 트랙 행(`virtualTrackWindow`)과 클립(`virtualClipWindow`)만 가상화하고 눈금은 `tickCount = floor(laneLength / tickStep) + 1` 전량을 `ticks.map(...)`으로 마운트했다. Inspector가 허용하는 최대 클립 길이 3600s(1시간)에서 기본 확대 1802개, 최대 확대(pps 140) 3603개 span이 DOM에 상주해 전체 DOM의 62~80%를 차지하고 스크롤·확대마다 전부 재조정됐다. `launcher/src/studio/cache.ts`에 `virtualRulerTicks(viewStartSec, viewEndSec, tickStep, laneLengthSec, overscanSec = 2)`를 추가해 보이는 시간창(±2s overscan)만 남기고, `StudioTimeline`이 `viewStart`/`viewEnd` 기준으로 눈금을 계산하게 했다. tickStep 사다리(1/2/5/10)와 10초 major 라벨 주기는 그대로다.
- **수정 전 재현**: `clip_a.mp4`(640×360·5s)를 업로드해 Inspector Duration을 **3600s**로 올린 1시간 타임라인에서 기본 확대(pps 44) 눈금 **1802개**·전체 DOM **2682개**, 최대 확대(pps 140) **3603개**·DOM **4483개**·확대→2 rAF **210.6ms**, 최소 확대(pps 18) 361개·DOM 1241개·**113.2ms**, 스크롤 20프레임 **531.5ms(26.6ms/프레임)**, 끝으로 스크롤 후 눈금 클릭 시 타임코드 **59:04.00**, 오류 0(`longtimeline-before.json`).
- **수정 후**: 같은 조건에서 기본 확대 눈금 **18개**·전체 DOM **541개**, 최대 확대 **13개**·DOM **534개**·확대→2 rAF **35.6ms**, 최소 확대 9개·DOM 537개·**22.1ms**, 스크롤 20프레임 **362.3ms(18.1ms/프레임)**, 끝으로 스크롤 후 눈금 클릭 타임코드 **59:04.00**(동일), 오류 0(`longtimeline-after.json`).
- **회귀 방지**: `E2: proxy cost ladder, timeline virtualization and frame meter`에 `virtualRulerTicks` 단언 추가(3602s 창에서 32개 이하, 0s 시작·major, 3588~3602 범위, 기본 확대 짝수 스텝·10초 major, laneLength 0이면 빈 배열)과 `StudioTimeline` 소스의 `virtualRulerTicks(viewStart, viewEnd, tickStep, laneLength, 2)` 호출·`tickCount` 제거 단언. `npm test` **98 passed / 0 failed**, `npm run build` 통과(index **463.61 kB / gzip 146.81 kB**). Rust 무변경으로 cargo 재실행 없음.
- 한계(정직): 1시간 타임라인 1개·headless Chrome 159·1600×1000에서 눈금 DOM 수와 확대/스크롤 프레임 시간만 측정했다. 확대/스크롤 ms는 공유 호스트 부하에 민감해 절대값보다 전후 비율이 의미 있고, 클립 3600s 상한을 넘는 프로젝트(여러 클립으로 더 긴 타임라인)·4K·다중 트랙 동시 편집·WebKitGTK 타임라인 성능은 미검증이다. 눈금·트랜스포트 라벨은 2026-12-28 04:31 절에서 `H:MM:SS`로 고쳤고, 클립/마커 툴팁과 Inspector의 초 단위 표기는 그대로 둔다.

## 장시간 타임코드 60분 이상 표기 실측 (2026-12-28 04:31~05:10 KST)

- **수정(fix-first)**: 트랜스포트 타임코드(`formatPreciseTime`), 눈금 틱 라벨, 눈금 읽기(`RulerTimecode`)가 모두 `분 = floor(sec/60)`로만 계산해 1시간 타임라인에서 `60:00.00`·`60:00`·`60:00.0`으로 표기됐다(2시간이면 `120:00`). `launcher/src/studio/model.ts`에 공용 `formatStudioTime(sec, fraction, padMinutes)`를 추가해 60분 미만은 종전 그대로 `M:SS(.f)`·`MM:SS.ff`(패딩 규칙 유지), 60분 이상은 `H:MM:SS(.f)`로 전환한다. `formatPreciseTime`은 `formatStudioTime(sec, "hundredths", true)`, 눈금 틱은 `formatStudioTime(tick.at)`, 눈금 읽기는 `formatStudioTime(playhead, "tenths")`로 위임했다.
- **수정 전 재현**: `clip_a.mp4`(640×360·5s)를 Inspector Duration 3600s로 올린 1시간 타임라인에서 시작 상태 트랜스포트 `00:00.00 / 60:00.00`·눈금 읽기 `0:00.0`·틱 라벨 `0:00 0:10 0:20 0:30`, 끝으로 스크롤해 마지막 눈금을 클릭하면 트랜스포트 `60:00.00`·눈금 읽기 `60:00.0`·틱 라벨 `59:30 59:40 59:50 60:00`, 오류 0(`longtimecode-before.json`).
- **수정 후**: 같은 조건에서 시작 상태 `00:00.00 / 1:00:00.00`·눈금 읽기 `0:00.0`·틱 라벨 `0:00 0:10 0:20 0:30`(1시간 미만 표기 동일), 끝으로 스크롤·클릭 시 트랜스포트 `1:00:00.00`·눈금 읽기 `1:00:00.0`·틱 라벨 `59:30 59:40 59:50 1:00:00`, 오류 0(`longtimecode-after.json`).
- **회귀 방지**: `E1: studio time labels switch to H:MM:SS from one hour` 계약 테스트 추가(0/59/3599/3600/7325, hundredths·tenths·padMinutes 조합 `00:05.25`·`59:04.00`·`1:00:00.00`·`1:00:00.5`·`1:01:01.50`, 음수·NaN → `0:00`, `StudioPreview`·`StudioTimeline`의 헬퍼 위임과 `Math.floor(tick.at / 60)` 제거 단언). `npm test` **99 passed / 0 failed**, `npm run build` 통과(index **463.70 kB / gzip 146.89 kB**). Rust 무변경으로 cargo 재실행 없음.
- 한계(정직): 1시간 타임라인 1개·headless Chrome 159에서 표기 문자열만 실측했다. 3시간·10시간 등 더 긴 타임라인, 내보내기 파일명 타임코드·WebKitGTK 표기 렌더는 미검증이다. 클립/마커 툴팁·선택 칩·Inspector 시작/끝·스테이지 코너는 2026-12-28 05:16 절에서 `H:MM:SS`로 통일했다. 측정 시점에 호스트 `duperemove`(ionice -c3)가 `/mnt/ssd240`을 스캔해 io pressure avg10이 50~98까지 올라 게이트가 열린 05:09~05:10 사이에만 빌드·실측을 실행했다.

## 장시간 클립·마커·Inspector 타임코드 표기 실측 (2026-12-28 05:16~05:36 KST)

- **수정(fix-first)**: 앞 절에서 트랜스포트·눈금만 `formatStudioTime()`으로 바꿔, 1시간을 넘는 타임라인에서 클립 aria-label(`3600.00s–7200.00s`)·선택 칩·Inspector 클립 id 카드의 시작/끝·스테이지 우하단 시계·마커 툴팁/`aria-label`이 여전히 초 단위로 남았다. `StudioTimeline.tsx`(클립 aria-label, 마커 `title`/`aria-label`, 선택 칩의 시작 시각), `StudioInspector.tsx`(클립 id 카드 시작/끝), `StudioPreview.tsx`(스테이지 코너 시계)의 타임코드만 `formatStudioTime(sec, "hundredths")`로 위임했다. 클립 길이(`3600.00s`), 페이드·프리즈·전환·키프레임 오프셋 등 길이/간격 표기는 초 단위를 그대로 유지했다.
- **실측 조건**: 실제 `fixtures/clip_a.mp4`(640×360·5.0s H.264)를 UI로 업로드한 뒤 Inspector Move에서 Duration **3600s** → Start **3600s**로 올려 2시간(7200s) 타임라인을 만들고, 타임라인 끝(2:00:00)으로 스크롤해 눈금을 클릭한 뒤 Add marker로 마커를 하나 추가했다(headless Chrome 159·1600×1000).
- **수정 전 재현**: 클립 aria-label `clip_a, 3600.00s–7200.00s`, 선택 칩 `Selected: clip_a · 3600.00s · 3600.00s`, Inspector 시작/끝 `3600.00s → 7200.00s`, 스테이지 코너 `7200.00s`, 마커 `Marker 1 · 7200.00s`(title)/`Marker Marker 1 7200.00s`(aria-label), 오류 0(`hourreadout-before.json`).
- **수정 후**: 같은 조건에서 클립 aria-label `clip_a, 1:00:00.00–2:00:00.00`, 선택 칩 `Selected: clip_a · 1:00:00.00 · 3600.00s`, Inspector `1:00:00.00 → 2:00:00.00`, 스테이지 코너 `2:00:00.00`, 마커 `Marker 1 · 2:00:00.00`/`Marker Marker 1 2:00:00.00`, 클립 길이 라벨은 `3600.00s` 유지, 오류 0(`hourreadout-after.json`). 타임라인 시작(0s) 상태에서는 클립 aria-label `clip_a, 0:00.00–1:00:00.00`, Inspector `0:00.00 → 1:00:00.00`, 스테이지 코너 `0:00.00`, 트랜스포트 `00:00.00 / 1:00:00.00`로 1시간 미만 규칙과 일치했다.
- **회귀 방지**: `E1: hour-plus clip and marker readouts use H:MM:SS` 계약 테스트 추가(클립 aria-label·마커 title/aria-label·선택 칩·Inspector 시작/끝·스테이지 코너의 `formatStudioTime(..., "hundredths")` 위임, 길이 표기 초 단위 유지, `formatStudioTime(3600/3725.25/3599.25)` 값 단언). `npm test` **100 passed / 0 failed**, `npm run build` 통과(index **463.72 kB / gzip 146.89 kB**). Rust 무변경으로 cargo 재실행 없음.
- 한계(정직): 2시간 타임라인 1개·headless Chrome 159·1600×1000에서 DOM 문자열만 실측했다. 10시간 같은 더 긴 타임라인·다중 클립/마커·내보내기 파일명은 미검증이다. Inspector 키프레임 오프셋(`{t}s`)·프로젝트 통계·페이드/프리즈/전환 등 길이 표기는 의도적으로 초 단위를 유지한다. `formatStudioTime`의 소수 절단(`Math.floor`)으로 `3599.99`가 `59:59.98`로 보이던 오차는 이어지는 05:46 절에서 반올림·자리올림으로 고쳤고, WebKitGTK 표기 렌더는 여전히 미검증이다. 측정 중 공유 호스트의 타 레인 `cargo`/`ffmpeg` 실행으로 io pressure avg10이 20~70 사이를 오갔고, 게이트가 열린 회차(avg10 9.6~10.9)에서만 빌드·실측을 순차 실행했다.

## 장시간 타임코드 반올림·자리올림 실측 (2026-12-28 05:46~06:05 KST)

- **수정(fix-first)**: `formatStudioTime()`이 `Math.floor((safe % 1) * 100)`·`Math.floor((safe % 1) * 10)`으로 소수부를 잘라 3599.99가 `59:59.98`, 3599.999가 `59:59.99`, 59.999가 `0:59.99`로 표시되고 초·분·시 경계를 넘기지 못했다. `launcher/src/studio/model.ts`의 `formatStudioTime()`을 표시 정밀도 스케일(`hundredths`=100·`tenths`=10·`none`=1)로 먼저 `Math.round(safe * scale)`한 뒤 `total`을 정수 나눗셈으로 시/분/초/소수로 쪼개도록 바꿔 반올림과 자리올림이 한 경로로 처리된다(정확한 틱 값은 종전 표기 그대로). 호출부(트랜스포트·눈금·클립·마커·Inspector·스테이지 코너)는 변경 없음.
- **실측 조건**: 실제 `fixtures/clip_a.mp4`(640×360·5.0s H.264)를 UI로 업로드하고 Inspector Duration에 **59.999 / 3599.99 / 3599.999**를 차례로 입력한 뒤(headless Chrome 159·1600×1000) 트랜스포트 총 시간·클립 aria-label·Inspector 시작/끝·선택 칩·클립 길이 라벨을 읽었다.
- **수정 전 재현**: 59.999 → 트랜스포트 `00:00.00 / 00:59.99`·클립 `0:00.00–0:59.99`·Inspector `0:00.00 → 0:59.99`, 3599.99 → `00:00.00 / 59:59.98`·`0:00.00–59:59.98`·`0:00.00 → 59:59.98`, 3599.999 → `00:00.00 / 59:59.99`·`0:00.00–59:59.99`·`0:00.00 → 59:59.99`, 길이 라벨 `60.00s / 3599.99s / 3600.00s`, 오류 0(`hourround-before.json`).
- **수정 후**: 같은 조건에서 59.999 → `00:00.00 / 01:00.00`·`0:00.00–1:00.00`·`0:00.00 → 1:00.00`, 3599.99 → `00:00.00 / 59:59.99`·`0:00.00–59:59.99`·`0:00.00 → 59:59.99`, 3599.999 → `00:00.00 / 1:00:00.00`·`0:00.00–1:00:00.00`·`0:00.00 → 1:00:00.00`, 길이 라벨 `60.00s / 3599.99s / 3600.00s` 유지, 스테이지 코너 `0:00.00`, 오류 0(`hourround-after.json`).
- **회귀 방지**: `E1: studio time rounding carries at the displayed precision` 계약 테스트 추가(3599.99→`59:59.99`, 3599.999→`1:00:00.00`, 59.999→`1:00.00`, 0.999 tenths→`0:01.0`, 0.29→`0:00.29`, 3599.996 none→`1:00:00`, 정확한 틱 3599.25/5.25/3661.5 유지). `npm test` **101 passed / 0 failed**, `npm run build` 통과(index **463.77 kB / gzip 146.91 kB**). Rust 무변경으로 cargo 재실행 없음.
- 한계(정직): Duration 3값·headless Chrome 159·1600×1000에서 DOM 문자열만 실측했다. 반올림 방식이라 표시 정밀도보다 작은 차이(예: tenths 표시 59.96s→`1:00.0`)는 표시상 다음 단위로 넘어가며, 이는 의도한 반올림 규약이다. 재생 중 프레임 레이트·WebKitGTK 표기 렌더·3시간 이상 타임라인·내보내기 파일명은 미검증이다. 측정 중 공유 호스트 타 레인의 `cargo`/`rustc` 실행으로 게이트가 자주 닫혀 io pressure avg10 2.7~13 창에서만 빌드·실측을 순차 실행했다.

## 이모지 ZWJ·국기·스킨톤·키캡 캡션 줄바꿈 실측 (2026-12-28 06:16~06:55 KST)

- **수정(fix-first)**: `wrapCaptionText()`(TS)와 `wrap_caption_text()`(Rust)가 `Array.from`/`chars()` 코드포인트 단위로 폭을 계산해 `👨‍👩‍👧‍👦` 한 글리프를 4×1200 + 3×920 = 7.56em로 과대 측정했고, 줄 경계가 `👨`/ZWJ 사이에 걸리면 ZWJ 시퀀스를 그대로 쪼개 서로 다른 줄에 깨진 이모지를 남겼다(`❤️`·`👍🏽`도 VS16·스킨톤을 별도 폭으로 계산). 두 구현에 동일한 클러스터 규칙(`captionClusterEnd` / `caption_cluster_end`: ZWJ+이모지 체인, VS15/VS16 FE0E/FE0F, 스킨톤 1F3FB–1F3FF, 태그 E0020–E007F, 키캡 20E3, 국기 지역지시자 쌍)을 추가해 클러스터를 1.2em 단위로 측정·줄바꿈하고, `appendLiteral`도 클러스터 중간에서 줄을 넘기지 않게 했다.
- **실측 조건**: production preview(`http://127.0.0.1:5932/?studio=stress`, headless Chrome 159·1600×1000)에서 새 프로젝트 → 타임라인 Add caption → Inspector Text 탭에서 캡션 내용을 6종 입력하고 `.studio-caption`의 `textContent` 줄 수·줄별 코드포인트 수·줄 경계 ZWJ 여부·렌더 높이를 읽었다(기본 42px·`white-space: pre`).
- **수정 전 재현**: `👨‍👩‍👧‍👦`×40 **9줄** [34,34,34,34,34,34,34,34,8]·줄 경계 ZWJ 분할 **true**·높이 173.6px, `🇰🇷`×40 3줄 [30,30,20], `❤️`×31 2줄 [34,28], `👍🏽`×31 3줄 [30,30,2], `👩‍💻`×31 3줄 [33,33,27], `가`×10+가족×6 2줄 [34,18]·분할 true, 줄 join은 입력과 동일, 오류 0(`emojiwrap-before.json`).
- **수정 후**: 같은 조건에서 `👨‍👩‍👧‍👦`×40 **2줄** [210,70]·분할 **false**·높이 **44.5px**, `🇰🇷`×40 2줄 [60,20], `❤️`×31 2줄 [60,2], `👍🏽`×31 2줄 [60,2], `👩‍💻`×31 2줄 [90,3], `가`×10+가족×6 **1줄** [52]·26.1px, 줄 join은 입력과 동일, 오류 0(`emojiwrap-after.json`). 각 줄 코드포인트 수가 Rust 단위 테스트 기대값과 일치한다.
- **회귀 방지**: `E3: emoji ZWJ, flags, skin tones and keycaps wrap as single clusters` 계약 테스트(가족 12개 1줄·40개 2줄 코드포인트 210/70, 국기 [60,20], 하트 [60,2], 스킨톤 [60,2], 기술자 [90,3], 키캡 1줄, 기존 한글 80자 35/35/10 유지)와 Rust `emoji_clusters_wrap_identically_to_preview` 단위 테스트를 추가. `npm test` **102 passed / 0 failed**, `cargo test studio::tests` **14 passed / 0 failed / 8 ignored**, `npm run build` 통과(index **464.70 kB / gzip 147.24 kB**).
- 한계(정직): 기본 42px·headless Chrome 159·DOM 문자열과 높이만 실측했다. 라틴 단어 안에 박힌 키캡(예 `a1️⃣`)은 단어 원자로 흡수되고, 이모지가 아닌 결합 문자(악센트 등)·RTL/아랍어·태국어·커닝/폰트 셰이핑은 여전히 미검증이다. FFmpeg `drawtext`가 이모지를 실제로 어떤 글리프로 그리는지(폰트 대체 포함)는 미실측이며, 프리뷰↔Rust 정합은 동일한 `wrap_caption_text` 출력(단위 테스트 기대값 일치)으로만 확인했다. WebKitGTK 표시도 미검증이다.

## 오디오 더킹·노멀라이즈 프리뷰↔FFmpeg 정합 실측 (2026-12-28 07:09~07:54 KST)

- **수정(fix-first)**: 프리뷰 `clipAudioGain()`은 `volume × 페이드 × (더킹 && 가청 voice 활성 ? 0.28 : 1) × (normalize ? 1.12 : 1)`의 결정적 모델인데, Rust `build_audio_node`/`finalize`는 `dynaudnorm=f=250:g=15:p=0.9`(소재 레벨에 따라 +12.5~+15.3 dB)와 `sidechaincompress=threshold=0.04:ratio=8:attack=20:release=350:makeup=1`(음성 레벨이 임계 0.04≈-28 dB 아래인 조용한 보이스는 거의 더킹하지 않음)를 적용해 프리뷰와 전혀 다른 레벨을 내보냈다. 게다가 `sidechaincompress`는 duck 그룹 스트림을 voice 그룹 길이에서 끝내고 `amix duration=longest`→`apad=whole_dur`가 남은 타임라인을 무음으로 채워(포스트 voice 꼬리 **-91.0 dB**, 5회 중 1회 출력 오디오 4.0s 절단) 내보내기 오디오가 프리뷰와 달라졌다. 두 구현을 같은 계약으로 통일했다: TS `STUDIO_DUCKING_GAIN=0.28`·`STUDIO_NORMALIZE_GAIN=1.12`, Rust `AUDIO_DUCKING_GAIN=0.28`·`AUDIO_NORMALIZE_GAIN=1.12`(normalize는 `volume=clip.volume*1.12`로 접음). Rust는 `AudioMixEntry{ducking,label,start,end}`를 모아 finalize에서 비-ducking 가청 클립의 타임라인 창을 병합(`merge_audio_windows`)하고 각 ducking 클립의 교차 구간(`intersect_audio_windows`)에 `volume=0.2800:enable='gte(t,a)*lt(t,b)+…'`를 `adelay` 이후에 적용한다(`audio_duck_enable`). `sidechaincompress`/`dynaudnorm`은 제거. i18n 힌트(ko/en)도 실제 동작(0.28× = -11 dB·1.12×)에 맞게 고쳤다.
- **실측 조건**: 실제 `fixtures/music.wav`(8.0s, mean -27.2 dB)와 `fixtures/voice.wav`(4.0s, mean -29.7 dB)를 production preview(`http://127.0.0.1:5932/?studio=stress`, headless Chrome 159·1600×1000)에 UI로 업로드해 타임라인 0s에 겹쳐 놓고 GainNode 게인을 읽었고, 같은 픽스처로 Rust `audio_mix_parity_evidence`가 640×360@30 H.264/AAC 타임라인 4종(bed-only / bed 더킹 + volume 0.0002 voice / bed normalize / bed 더킹 + volume 1.0 voice)을 실제 렌더해 ffmpeg `volumedetect`로 0.5–3.5s 창·4.5–7.5s 꼬리·오디오 길이를 쟀다.
- **수정 전 재현**: 구 체인(bd79fd5)에서 조용한 voice(volume 0.0002)일 때 더킹 창 gain **0.0 dB**(재실행 -0.4 dB) vs 프리뷰 계약 **-11.06 dB**, normalize 창 **+12.5 dB**(전체 평균 +15.3 dB) vs 프리뷰 **+0.98 dB**, voice 종료 후 꼬리 **-91.0 dB(무음)**, 같은 타임라인 5회 중 1회가 4.0s로 절단(`mix-parity-before.json`). 기존에 찍어 둔 `outputs/evidence-multitrack.mp4`도 4.55–4.75s가 -91.0 dB였다.
- **수정 후(프리뷰 실측)**: t=1.0s(voice 구간) music **0.2800**·voice **1.0000**(meter 128%), t=5.0s(voice 종료) music **1.0000**; music normalize ON에서 0.2800→**0.3136**(voice 구간)·1.0000→**1.1200**(voice 종료); voice normalize까지 ON에서 music 0.3136·voice **1.1200**(meter 143%); music volume 0.5에서 **0.1568**(=0.5×0.28×1.12), 오류 **0**(`mix-parity-preview.json`).
- **수정 후(FFmpeg 실렌더)**: 더킹 창 **-37.8 dB** vs 기준 창 -26.7 dB → **-11.10 dB**(프리뷰 계약 -11.06 dB, Δ0.04), normalize 창 -25.8 vs -26.7 → **+0.90 dB**(계약 +0.98 dB, Δ0.08 — volumedetect 0.1 dB 분해능), normalize 전체 평균 -25.8(=기준 -26.7+0.9), post-voice 꼬리 **-26.7 dB**(기준과 동일, 무음 아님), 4케이스 모두 오디오 길이 **8.000s**, 생성 그래프에 `sidechaincompress`/`dynaudnorm` 0회·`volume=0.2800:enable='gte(t,0.0000)*lt(t,4.0000)'` 확인(`mix-parity-ffmpeg.json`, `outputs/mix-parity-*.{mp4,filter.txt}`).
- **회귀 방지**: TS 계약 테스트 `E3: audio mix parity contract is shared by the preview and the Rust renderer`(두 상수·FFmpeg 경로 lock, 0.5×0.28×1.12=0.1568, 조용한 voice 0.001도 더킹·0.0001은 제외)와 Rust 단위 테스트 `audio_mix_contract_matches_preview_gain_model`(겹친 voice 창 병합 0.5–1.5+2.0–5.0·0.0001 클립 제외·normalize 1.12×), 실제 렌더 `audio_mix_parity_evidence`(ignored) 추가. `npm test` **103 passed / 0 failed**, `npm run build` 통과(index **464.76 kB / gzip 147.31 kB**), `cargo test studio::tests` **15 passed / 0 failed / 9 ignored**, stress 64트랙 재생 **59.6/58.8/59.6fps**·최대 33.4ms·>50ms 0·레이어 1·오류 0.
- 한계(정직): normalize는 이제 프리뷰와 같은 고정 1.12×(+0.98 dB) 부스트로, 소재 레벨을 다이내믹하게 고르는 `dynaudnorm`(+12.5~15.3 dB)을 제거했다(2-pass 라우드니스 정규화는 미구현). 더킹은 공격/릴리즈 없는 정적 0.28 게이트(프리뷰와 동일)라 voice 경계에서 최대 오디오 프레임 1개(≈21ms) 계단이 생길 수 있다. FFmpeg `alimiter=limit=0.95`는 남아 있어 여러 클립 합이 0.95를 넘는 순간에는 WebAudio 리미터가 없는 프리뷰와 다를 수 있다. 실측은 music.wav+voice.wav 2클립·WAV 1쌍·640×360 렌더, WebKitGTK 프리뷰는 미검증이며, stress fps는 공유 호스트 load 6.8~9.1(4코어)에서 측정돼 직전 회차 60.0fps와 달리 58.8~59.6fps가 섞였다(audioMixAt 변경은 상수 치환뿐).

## 동적 레벨링·공용 소프트니 리미터 프리뷰↔FFmpeg 정합 실측 (2026-12-28 08:16~09:19 KST)

- **수정(fix-first)**: 이전 계약의 normalize는 고정 **1.12×**(+0.98 dB)라 조용한 소재를 살리지 못하고 큰 소재는 과하게 올렸으며, FFmpeg은 별도 `alimiter=limit=0.95`를 쓰는데 프리뷰에는 리미터가 없어 여러 클립 합이 0.95를 넘으면 프리뷰와 내보내기가 갈라졌다. 공용 `StudioPeaks.peak`(full-bandwidth peak, 160 buckets max 폴백)를 추가하고 normalize를 **target peak 0.90·gain clamp 0.25~4.0(±12 dB)** 계약으로 바꿨다. Rust `analyze_audio_peak()`는 `astats`로 peak를 재고 `.peaks` 캐시에 `peak: Option<f64>`로 저장하며, `ResolvedMedia.peak`를 거쳐 `build_audio_node`의 `normalize_gain_for_peak()`에 적용한다. 브라우저/MockCore는 blob을 WebAudio로 decode해 같은 peak와 160 buckets를 계산한다. 리미터는 FFmpeg `alimiter`를 제거하고 공용 점별 soft-knee `aeval`(knee 0.92·ceiling 0.95)로 교체했으며, TS `studioLimiterSample()`/`studioLimiterCurve()`와 Rust `audio_limiter_expr()`가 같은 식을 쓴다. preview는 모든 클립 GainNode를 공용 master GainNode로 합친 뒤 단일 8001-point `WaveShaperNode`(oversample none)를 통과시킨다. 실측 중 gain 변경이 `volume` 1로 clamp된 상태에서 effect가 재실행되지 않아 GainNode가 이전 값(normalize 4.000→duck 1.120 등)으로 남는 dependency 누락을 발견해 `[gain, …]`으로 고쳤고, WaveShaper 미지원 폴백도 destination에 연결했다. `sidechaincompress=`/`dynaudnorm=`/`alimiter=`는 production 그래프에서 0회다.
- **실측 조건**: 실제 `fixtures/sine025-4s.wav`(0.25 진폭 4.0s)·`music.wav`(8.0s)·`voice.wav`(4.0s)를 production preview(`http://127.0.0.1:5932/?studio=stress`, headless Chrome 159·1600×1000)에 UI로 업로드해 `data-audio-gain`과 실제 clip GainNode·WaveShaper curve·post-limiter analyser peak를 읽었다. 같은 픽스처로 Rust `audio_mix_parity_evidence`가 640×360@30 H.264/AAC 7케이스(music bed/quiet-voice duck/voice duck/normalize clamp, sine bed/normalize/limiter)를 실제 렌더하고 FFmpeg `volumedetect`·구간 peak 및 pre-AAC filter peak를 쟀다.
- **수정 후(preview)**: sine peak 0.250008 → normalize **3.600**(실제 GainNode 3.5999, 데이터 gain 3.600), volume 1.2 → **4.320**(GainNode 4.3199); curve 길이 **8001**·양 끝 **-0.950000/0.950000**·oversample none, 재생 중 post-limiter analyser peak **0.949999988**·표본 147,456·오류 **0**. music peak 0.083377 → clamp **4.000**(GainNode 4.0), voice 1.000; auto ducking ON에서 music **1.120**(GainNode 1.12·data 1.120), voice 1.000; voice 종료 t=5.0s에서 music **4.000**으로 복귀했다(`dynamic-audio-preview.json`).
- **수정 후(FFmpeg 실렌더)**: music peak **0.083377**→normalize **4.000**(+12.04 dB, 계약 +12.041), sine peak **0.250008**→normalize **3.599890**(+11.13 dB, 계약 +11.126), sine volume 1.2→**4.319868**, limiter 입력 peak **1.0800**, pre-AAC peak **0.949999988**(ceiling 0.95), sine normalize pre-AAC **0.899975**(target 0.90). quiet-voice duck 창 **-38.2 dB** vs bed -27.2 dB → **-11.00 dB**(계약 -11.057, Δ0.06), normalize 창 **-15.2 dB** vs -27.2 → **+12.04 dB**, post-voice 꼬리 **-27.2 dB**(무음 아님), 7케이스 모두 오디오 길이 **8.000/4.000s**, `aeval=exprs='` 7/7·`alimiter=`/`sidechaincompress=`/`dynaudnorm=` 0/7(`mix-parity-ffmpeg.json`, `outputs/mix-parity-*.{mp4,filter.txt}`). AAC 디코드 후 `volumedetect` max는 sine limiter 케이스에서 **0.0 dB**(steady peak -0.2 dB)로 시작 transient overshoot가 남지만, 필터 이후 리미터 입력은 정확히 0.95로 제한됨을 별도 pre-AAC 측정으로 확인했다.
- **회귀 방지**: TS `E3: audio mix parity contract is shared by the preview and the Rust renderer`를 peak normalize 상수·clamp·soft-knee 샘플·8001점 curve·Rust mirror·금지 필터 3종 부재로 갱신하고, preview 오디오 계약에 `previewMixInput` 연결·`[gain, …]` dependency를 추가했다. Rust `normalize_gain_and_limiter_contract_match_preview`와 필터 플랜 단위 테스트, `audio_mix_parity_evidence`(ignored) 실렌더를 추가·강화했다. `npm test` **103 passed / 0 failed**, `npm run build` 통과(index **467.25 kB / gzip 148.37 kB**), `cargo test studio::tests` **16 passed / 0 failed / 9 ignored**, parity 실렌더 **1 passed**.
- 한계(정직): normalize는 peak 기반 레벨링이며 LUFS 2-pass 라우드니스 정규화가 아니다. `analyze_audio_peak`는 `astats` Overall(채널별 최대)을, 브라우저 decoder는 `peakAcrossChannels()`(채널별 최대)를 써서 역위상 stereo도 per-channel peak로 normalize한다(2026-12-28 09:46 절). 다만 preview는 전체 오디오 자산의 peak를 비동기로 준비하므로 peak 준비 전 normalize는 unity(1.0)로 재생되고, 2026-12-28 10:16 절에서 160k AAC 8케이스의 최종 디코드 sample/true peak가 0 dBFS 아래임을 확인했지만 고주파·노이즈성 소재는 2026-12-28 10:46 절에서 4× oversampling·AAC PNS/TNS 비활성으로 실측했고(잔여 overshoot 포함), 다른 AAC 비트레이트/코덱의 일반성은 미검증이고, WebKitGTK의 네이티브 volume 경로(공용 리미터 없음), 4개 이상 동시 클립·다중 트랙·4K·장시간·압축 포맷·실제 스피커 지연은 미검증이다.

## 스테레오 per-channel peak normalize 정합 실측 (2026-12-28 09:46~10:05 KST)

- **수정(fix-first)**: normalize의 입력 peak를 계산할 때 Rust `analyze_audio_peak()`는 `aformat=channel_layouts=mono`로, 브라우저 `decodedAudioPeaks()`는 `(L+R)/2`로 먼저 mono 다운믹스했다. 이 방식은 역위상 stereo(L=+x, R=-x)의 피크를 0으로 상쇄해 normalize를 1.0×로 두고, 실제로는 각 채널이 0.35로 들리는데도 target 0.90을 적용하지 못한다. Rust는 `astats=metadata=0:reset=0`의 Overall Peak(모든 채널 중 최대)을 읽도록 mono downmix를 제거했고, TS에는 `peakAcrossChannels()`(모든 채널의 `max |sample|`)를 추가해 MockCore/브라우저 decode peak에 사용한다. 160-bucket 파형은 기존처럼 mono 호환 다운믹스를 유지하되 normalize gain은 per-channel peak를 쓴다.
- **실측 조건**: 실제 `fixtures/stereo-antiphase-4s.wav`(48kHz stereo PCM, L=+0.35·R=-0.35 1kHz 4.0s)를 UI로 업로드한 production preview(`http://127.0.0.1:5932/?studio=stress`, headless Chrome 159)와 Rust `audio_mix_parity_evidence` 640×360@30 H.264/AAC 실렌더에서 normalize ON 클립의 gain·pre-AAC peak·오디오 길이를 측정했다. 기존 `music.wav`/`voice.wav`/`sine025-4s.wav` 7케이스도 같은 실행에서 회귀 확인했다.
- **수정 전 재현**: 같은 anti-phase WAV를 구 `aformat=channel_layouts=mono,astats`로 재면 Overall peak **`-inf` dB**(L/R 상쇄) → normalize gain **1.000**이 되어 각 채널은 0.35에 머문다. per-channel `astats`는 **-9.118223 dB = 0.350017**로, 올바른 gain은 **2.571305**다(`stereo-peak-before.json`).
- **수정 후**: preview normalize ON에서 data gain **2.571**·실제 clip GainNode **2.5713**, master limiter 이후 per-channel analyser peak **0.9000**, 오류 **0**; 기존 sine normalize **3.600**·volume 1.2 **4.320**·post-limiter **0.9500**·music duck **1.120**·tail **4.000**도 그대로 유지됐다(`stereo-peak-preview.log`, `dynamic-audio-preview.json`). FFmpeg 실렌더는 anti-phase peak **0.350017**→normalize **2.571305**, 그래프의 normalize gain 방출 확인, pre-AAC peak **0.899971**(target 0.90), 오디오 길이 **4.000s**; 기존 7케이스도 peak/duck/normalize/limiter 수치가 동일하고 모든 오디오 길이가 **8.000/4.000s**였다(`mix-parity-ffmpeg.json`, `stereo-peak-parity.log`).
- **회귀 방지**: TS `E3: audio mix parity contract…`에 `peakAcrossChannels()`의 역위상·한 채널 무음 단언과 Rust mono downmix 금지·`astats=metadata=0:reset=0`·MockCore per-channel 사용 단언을 추가했다. Rust `audio_mix_parity_evidence`에 `stereo-antiphase-4s.wav` fixture와 `mix-parity-antiphase` 실렌더 케이스(기대 normalize gain 2.5713·pre-AAC 0.899971 단언)를 추가했다. `npm test` **103 passed / 0 failed**, `npm run build` 통과(index **467.40 kB / gzip 148.27 kB**), `cargo test studio::tests` **16 passed / 0 failed / 9 ignored**, parity 실렌더 **1 passed**.
- 한계(정직): 이번 수정은 채널별 sample peak 정합이며 true-peak/LUFS 레벨링은 아니다. 다만 2026-12-28 10:16 절에서 공용 리미터 target 0.88·knee 0.88·ceiling 0.89로 낮춰 160k AAC 8케이스의 최종 디코드 sample/true peak가 0 dBFS 아래임을 확인했고, 고주파·노이즈성 소재는 2026-12-28 10:46 절에서 실측했고(잔여 overshoot 포함), 다른 비트레이트/코덱의 일반성은 미검증이다. preview는 peak를 비동기로 준비하므로 준비 전 normalize는 unity로 재생된다. 2채널 anti-phase 1kHz WAV·640×360 H.264/AAC·headless Chrome 159만 실측했으며, 4채널 이상·WebKitGTK 네이티브 volume 경로·4K·장시간·실제 스피커 지연은 미검증이다.

## AAC 헤드룸·디코드 true-peak 안전 마진 실측 (2026-12-28 10:16~10:39 KST)

- **수정(fix-first)**: normalize target 0.90·knee 0.92·ceiling 0.95 계약은 pre-AAC 샘플 피크만 0.95로 제한하고 lossy AAC 인코딩/디코딩에서 생기는 overshoot 여유가 없었다. 직전 실측에서 sine limiter 케이스의 final AAC `volumedetect` max가 0.0 dBFS로 남았고, `volumedetect`는 0 dBFS에서 clamp되어 초과 폭을 숨긴다. TS `STUDIO_NORMALIZE_TARGET_PEAK=0.88`·`STUDIO_LIMITER_KNEE=0.88`·`STUDIO_MIX_CEILING=0.89`와 Rust `AUDIO_NORMALIZE_TARGET_PEAK=0.88`·`AUDIO_LIMITER_KNEE=0.88`·`AUDIO_MIX_CEILING=0.89`를 같은 값으로 바꿔 preview WaveShaper·FFmpeg `aeval`·Inspector 힌트를 공용 계약으로 유지했다. Rust 실렌더는 `ffmpeg_decoded_peak_db()`로 최종 AAC를 `f32le`로 디코드한 전 샘플의 정확한 sample peak를, `ffmpeg_true_peak_db()`로 `ebur128=peak=true`의 4× oversampling true peak를 측정하고 모든 케이스에 `< 0 dBFS` 단언을 추가했다.
- **실측 조건**: 실제 8초/4초 WAV `music.wav`·`voice.wav`·`sine025-4s.wav`·`stereo-antiphase-4s.wav`를 640×360@30 H.264/160k AAC로 실렌더한 8케이스(`mix-parity-*`)와 production preview(`http://127.0.0.1:5932/?studio=stress`, headless Chrome 159·1600×1000)를 사용했다. FFmpeg 실렌더 결과는 `/mnt/ssd120/evidence/fullmoon-studio/mix-parity-ffmpeg.json`, preview는 `aac-headroom-preview.json`에 보관했다.
- **수정 후(FFmpeg 실렌더)**: 8/8 케이스 모두 최종 AAC 디코드 sample peak **-21.41/-21.34/-9.30/-21.55/-11.13/-0.872/-0.533/-0.515 dBFS**, true peak **-21.4/-21.3/-9.3/-21.6/-11.1/-0.9/-0.5/-0.5 dBFS**로 0 dBFS 미만이다. sine limiter(volume 1.2)는 normalize gain **4.224**, limiter 입력 peak **1.056**→pre-AAC ceiling **0.8900**→최종 decoded **-0.533 dBFS**·true peak **-0.5 dBFS**; sine normalize는 gain **3.520**·pre-AAC **0.8800**→decoded **-0.872 dBFS**·true peak **-0.9 dBFS**; anti-phase는 peak **0.350017**→gain **2.514**·pre-AAC **0.8800**→decoded **-0.515 dBFS**·true peak **-0.5 dBFS**. 모든 케이스 오디오 길이 **8.000/4.000s**, `aeval=exprs='` 8/8·`alimiter=`/`sidechaincompress=`/`dynaudnorm=` 0/8, normalize gain 방출 4/4(`mix-parity-ffmpeg.json`).
- **수정 후(preview)**: sine normalize gain **3.520**, volume 1.2 limiter 입력 **4.224**, post-limiter peak **0.8900**·WaveShaper endpoint **0.8900**; anti-phase normalize gain **2.514**·post-limiter per-channel peak **0.8800**; music duck **1.120**·tail **4.000**, 오류 **0**(`aac-headroom-preview.json`, `aac-headroom-preview-run.log`). 수정 전 preview 계약 값 **3.600/4.320/2.571/0.9500**에서 각각 AAC 헤드룸을 확보한 값으로 내려갔다.
- **회귀 방지**: TS `E3: audio mix parity contract…`의 상수·normalize 샘플·soft-knee 샘플·curve endpoint·Rust mirror·gain 계약을 `.88/.89/.88`로 갱신하고, Rust `normalize_gain_and_limiter_contract_match_preview`·필터 플랜 기대값을 갱신했다. `audio_mix_parity_evidence`는 최종 AAC decoded sample peak·true peak를 JSON에 기록하고 `< 0 dBFS`를 단언한다. `npm test` **103 passed / 0 failed**, `npm run build` 통과(index **467.40 kB / gzip 148.27 kB**), `cargo test studio::tests` **16 passed / 0 failed / 9 ignored**, parity 실렌더 **1 passed**.
- 한계(정직): 이번 측정은 1kHz sine·music·voice·anti-phase WAV를 160k AAC-LC 8케이스로 인코딩한 결과이며, 고주파 16kHz tone·white noise는 아래 2026-12-28 10:46 절에서 4× oversampling과 AAC PNS/TNS 비활성으로 다시 실측했고(잔여 overshoot 포함), 다른 AAC 비트레이트/프로파일·HE-AAC·다른 lossy 코덱·장시간/4K 렌더에서 0 dBFS 미만을 일반 보장하지 않는다. true peak는 `ebur128=peak=true`의 4× oversampling 보고값(0.1 dB 반올림)이고 LUFS 라우드니스 정규화는 아니다. preview는 peak를 비동기로 준비하므로 준비 전 normalize는 unity로 재생된다. 2채널·headless Chrome 159만 실측했으며, 4채널 이상·WebKitGTK 네이티브 volume 경로·실제 스피커 지연은 미검증이다.

## 고주파·노이즈 4× oversampling·AAC 안전성 실측 (2026-12-28 10:46~11:50 KST)

- **수정(fix-first)**: `0f90b7c` 공용 리미터는 48kHz 샘플에서만 `aeval`을 평가해 16kHz 사인처럼 샘플 사이 피크가 큰 소재(샘플 peak 0.2165·재구성 true peak 0.25)와 white noise의 inter-sample peak를 놓쳤고, native AAC-LC의 PNS/TNS가 디코드 피크를 추가로 키웠다. TS `STUDIO_LIMITER_OVERSAMPLE="4x"`·`STUDIO_LIMITER_OVERSAMPLE_RATE=192000`을 추가해 preview `WaveShaperNode.oversample`을 `4x`로, Rust `finalize()`는 `[mixed]aresample=192000,aeval=...,aresample=48000,...`로 4× oversampling한 뒤 48kHz로 되돌리도록 했다. 납품 AAC `ffmpeg_pass_args()`에는 `-aac_pns 0 -aac_tns 0`을 추가해 dense noise·고주파 톤의 디코드 overshoot를 줄였다.
- **실측 조건**: 실제 `fixtures/tone16k-4s.wav`(48kHz 16kHz sine, sample peak 0.2165)·`noise-4s.wav`(48kHz stereo white noise, sample peak 0.1768)를 기존 8케이스에 추가해 640×360@30 H.264/160k AAC 총 10케이스를 `audio_mix_parity_evidence`로 실렌더했고, production preview(`http://127.0.0.1:5932/?studio=stress`, headless Chrome 159·1600×1000)에 같은 파일을 UI로 업로드해 gain·oversample·post-limiter peak를 쟀다. 증거는 `/mnt/ssd120/evidence/fullmoon-studio/mix-parity-ffmpeg.json`·`hf-limiter-preview.json`·`hf-limiter-*.log`.
- **수정 전 재현(48kHz limiter·default AAC)**: tone16k pre-AAC sample peak 0.866·true peak **+1.0 dBFS**→decoded sample **+1.20 dBFS**·true **+2.0 dBFS**; white noise pre-AAC sample peak 0.707·true peak **+2.6 dBFS**→decoded sample **+3.29 dBFS**·true **+3.3 dBFS**. 즉 0.89 ceiling으로도 16kHz/노이즈는 AAC 디코드에서 0 dBFS를 크게 넘었다.
- **수정 후(FFmpeg 실렌더)**: 16kHz tone normalize gain **4.000**, pre-AAC sample peak **0.8890**·true peak **+0.2 dBFS**, 최종 decoded sample **-1.096 dBFS**·true **+0.1 dBFS**; white noise gain **4.000**, pre-AAC sample peak **0.8631**·true peak **+0.6 dBFS**, decoded sample **+0.894 dBFS**·true **+1.1 dBFS**. 기존 8케이스는 decoded sample **-21.509~-0.437 dBFS**·true **-21.5~-0.4 dBFS**로 모두 0 dBFS 미만을 유지했고(sine normalize -0.437/-0.4, sine limiter -0.623/-0.6, anti-phase -0.459/-0.5), 모든 오디오 길이 **8.000/4.000s**, `limiterOversampleRate=192000` 10/10, `-aac_pns 0 -aac_tns 0` 10/10이다.
- **수정 후(preview)**: sine gain **3.520**·limiter 입력 **4.224**·post-limiter **0.8905**, anti-phase gain **2.514**·node **2.5142**·post-limiter **0.8800**; tone16k/noise gain **4.000**, `oversample="4x"` 6/6, post-limiter sample peak **0.9582/0.9935**, 오류 **0**(`hf-limiter-preview.json`). 4× WaveShaper가 샘플 사이 피크를 제한해 `none`의 재구성 피크(톤 1.0·노이즈 2.6 dBFS)보다 낮아졌지만, WebAudio 4× 필터와 FFmpeg swr의 downsampling 응답 차이로 preview post-limiter **0.9582/0.9935**가 FFmpeg pre-AAC **0.8890/0.8631**보다 높게 남는다.
- **회귀 방지**: TS `E3: audio mix parity contract…`에 oversample 상수·Rust `aresample=192000→48000`·preview `WaveShaper.oversample="4x"`·납품 AAC `-aac_pns 0 -aac_tns 0`를 추가했다. Rust `normalize_gain_and_limiter_contract_match_preview`는 `AUDIO_LIMITER_OVERSAMPLE_RATE=192000`을, `audio_mix_parity_evidence`는 16kHz/노이즈 fixture·pre-AAC true-peak 측정(`ebur128=peak=true`)·기존 8케이스 `<0 dBFS`·tone decoded `<1.0 dBFS`/true `<0.8 dBFS`·noise decoded `<1.25 dBFS`/true `<1.5 dBFS`를 단언한다. `npm test` **103 passed / 0 failed**, `npm run build` 통과(index **467.40 kB / gzip 148.27 kB**), `cargo test studio::tests` **16 passed / 0 failed / 9 ignored**, parity 실렌더 **1 passed**.
- 한계(정직, 이 절 시점): 160k AAC-LC에서도 white noise는 decoded sample **+0.894 dBFS**·true **+1.1 dBFS**, 16kHz tone true peak **+0.1 dBFS**로 0 dBFS 미만을 보장하지 못했고 당시 두 케이스는 `<0 dBFS` 단언 대신 bounded residual을 기록·단언했다. 이 잔여는 아래 2026-12-28 12:01 절의 AAC true-peak preflight trim으로 해소했다(수정 후 두 케이스 모두 true **-0.6 dBFS**). 128k capped AAC·HE-AAC/다른 lossy 코덱·4채널 이상·4K/장시간·WebKitGTK 네이티브 volume 경로는 미검증이며, preview와 FFmpeg의 4× downsampling 필터 차이로 고주파/노이즈에서 레벨 차이가 남는다. true peak는 `ebur128=peak=true`의 0.1 dB 반올림이고 LUFS 정규화가 아니다.

## AAC true-peak preflight trim 실측 (2026-12-28 12:01~12:45 KST)

- **수정(fix-first)**: `0b60d7b`의 4× limiter와 AAC PNS/TNS 비활성은 160k AAC-LC에서 16kHz tone true peak **+0.1 dBFS**·white noise true peak **+1.1 dBFS**를 남겼고, native AAC-LC의 재구성 피크는 입력 레벨에 대해 비단조적이었다(16kHz tone trim 1.0→+0.1·0.95→+0.6·0.90→-0.8 dBFS, white noise trim 1.0→+1.1·0.90→+0.1·0.85→-0.5·0.84→0.0·0.83→-0.6 dBFS). `launcher/src-tauri/src/studio.rs`에 `AUDIO_AAC_TRUE_PEAK_TARGET_DB=-0.25`·`AUDIO_AAC_TRIM_SAFETY=0.96`·`AUDIO_AAC_TRIM_MIN=0.25`·`AUDIO_AAC_TRIM_ATTEMPTS=4`를 추가했다. `compute_aac_audio_trim()`은 납품 AAC와 같은 bitrate(160k, capped 128k)·PNS/TNS 비활성·48kHz stereo 설정으로 audio-only AAC probe를 인코딩한 뒤 `ebur128=peak=true`로 decoded true peak를 실측한다. 최초 측정이 target을 넘으면 `10^((target-peak)/20)*0.96` 후보로 다시 측정하고, 통과할 때까지 최대 4회 실제 측정하되 지금까지 측정한 최저 peak의 trim을 반환해 baseline보다 악화되지 않게 했다. 최종 render graph는 limiter 뒤 `aresample=48000,volume={trim}`으로 AAC 입력을 낮춘다. audio-only graph는 visual/text/sticker layer와 `[vout]`을 제거하고 오디오 입력만 동일하게 구성하며, `StudioRenderResult.audioTrim`·TS 타입·MockCore에도 trim 값을 노출한다.
- **실측 조건**: 기존 10케이스(8 baseline + 16kHz tone + white noise)를 640×360@30 H.264/160k AAC-LC로 production `render_core` 실렌더했다. 증거는 `/mnt/ssd120/evidence/fullmoon-studio/mix-parity-ffmpeg.json`, `aac-trim-before.json`, `outputs/mix-parity-*.{mp4,filter.txt}`, `aac-trim-parity.log`에 보관했다.
- **수정 후(FFmpeg 실렌더)**: 10/10 모두 decoded sample peak **-21.509~-0.437 dBFS**, true peak **-21.5~-0.4 dBFS**로 0 dBFS 미만이다. 16kHz tone은 audioTrim **0.922086**(-0.70 dB), decoded sample **-1.676 dBFS**, true **-0.6 dBFS**(기존 true +0.1), pre-AAC sample **0.819770**·true **-0.5 dBFS**(기존 +0.2); white noise는 audioTrim **0.821810**(-1.70 dB), decoded sample **-0.945 dBFS**, true **-0.6 dBFS**(기존 true +1.1), pre-AAC sample **0.709276**·true **-1.1 dBFS**(기존 +0.6). 기존 8케이스는 audioTrim **1.000000**, decoded **-21.359~-0.437 dBFS**, true **-21.5~-0.4 dBFS**를 유지했다. 모든 오디오 길이 **8.000/4.000s**, `limiterOversampleRate=192000` 10/10, final graph trim 반영 10/10, `alimiter=`/`dynaudnorm=`/`sidechaincompress=` 0/10이다.
- **회귀 방지**: TS `E3: audio mix parity contract…`에 target/safety/min/attempts 상수·`compute_aac_audio_trim()`·audio-only graph·`ebur128=peak=true`·MockCore `audioTrim`을 추가했다. Rust `normalize_gain_and_limiter_contract_match_preview`는 target/safety/min/attempts·bitrate helper·EBU peak parser를, `audio_mix_contract_matches_preview_gain_model`·`filter_graph_plan_exercises_every_effect_path`는 post-limiter trim과 audio-only graph가 visual layer를 제외함을 검증한다. `audio_mix_parity_evidence`는 전 10케이스 decoded/true `<0 dBFS`, tone/noise `audioTrim<1.0`, final graph trim 반영을 단언한다. `npm test` **103 passed / 0 failed**, `npm run build` 통과(index **467.41 kB / gzip 148.28 kB**), `cargo test studio::tests` **16 passed / 0 failed / 9 ignored**, parity 실렌더 **1 passed**.
- 한계(정직): trim은 납품 AAC 실측 기반이므로 프리뷰에는 같은 trim이 적용되지 않는다. target을 넘는 고주파/노이즈 소재에서는 내보내기 레벨이 프리뷰보다 최대 약 0.7~1.7 dB 낮아질 수 있다(일반 8케이스는 trim 1.0으로 차이 없음). 오디오가 있는 모든 렌더는 audio-only AAC probe를 최소 1회 추가로 수행한다. 160k AAC-LC 2채널 48kHz·640×360·4s/8s fixture만 실측했고, 128k capped·HE-AAC/다른 lossy 코덱·4채널 이상·4K/장시간·WebKitGTK 네이티브 경로는 미검증이다. true peak는 `ebur128=peak=true`의 4× oversampling 0.1 dB 반올림이며 LUFS 라우드니스 정규화가 아니다.

## AAC 128k capped true-peak trim 검증·프로브 상한 실측 (2026-12-28 12:46~13:40 KST)

- **수정(fix-first)**: `574b68d`는 160k AAC-LC만 실측했고 128k capped 경로는 미검증이었다. 128k에서는 native AAC-LC 재구성 true peak가 더 크게 비단조적이어서(사전 sweep: 16kHz tone trim 1.0→+0.9·0.95→+0.5·0.92→+5.6·0.90→+1.1·0.85→+4.1·0.82→-1.7 dBFS, white noise 1.0→+2.6·0.92→+0.2·0.85→+1.0·0.80→+0.2·0.78→-0.4·0.70→-2.0 dBFS) 기존 4회 목표 보정이 bump에 걸리면 target을 넘는 master를 그대로 반환할 수 있었다. `launcher/src-tauri/src/studio.rs`에서 스텝 계산을 순수 함수 `next_aac_trim()`으로 분리하고 `AUDIO_AAC_TRIM_MAX_PROBES=6` 상한을 추가했다. 앞 4회 프로브는 기존처럼 true-peak target(-0.25 dBFS) 기준 안전 스텝을 밟고, 4회를 소진해도 target을 넘으면 남은 최대 2회는 `trim×0.5`로 줄이는 유한 fallback을 수행한다. audio-only AAC probe에는 `-vn`을 명시했다. 반환값은 항상 실측 최저 peak의 trim이다.
- **실측 조건**: `audio_mix_parity_evidence`를 640×360@30 H.264·4s·`cap_mb: Some(1)`로 확장해 16kHz tone·white noise normalize 케이스를 실제 capped export(소프트웨어 2-pass H.264·128k AAC)로 렌더하고, 같은 실행에서 기존 10케이스(8 baseline+160k tone/noise)를 회귀 확인했다. 증거는 `/mnt/ssd120/evidence/fullmoon-studio/mix-parity-ffmpeg.json`, `outputs/mix-parity-*-capped-128k.{mp4,filter.txt}`, `aac-128k-parity.log`에 보관했다.
- **실측 결과(128k capped)**: 16kHz tone은 AAC 실측 bitrate **128035 bps**, audioTrim **0.840952**(-1.50 dB), decoded sample peak **-2.698 dBFS**, true peak **-1.5 dBFS**(trim 없음 +0.9), 파일 **73625 B**(1 MB 상한), 오디오 길이 **4.000s**다. white noise는 bitrate **127766 bps**, audioTrim **0.691467**(-3.20 dB), decoded sample peak **-1.180 dBFS**, true peak **-0.8 dBFS**(trim 없음 +2.6), 파일 **73490 B**, 길이 **4.000s**다. 두 케이스 모두 `volume={trim}`이 최종 graph에 반영됐고 `alimiter=`/`dynaudnorm=`/`sidechaincompress=` **0/2**, `limiterOversampleRate` **192000**이다. 기존 10케이스는 audioTrim **1.000000**(8 baseline)·**0.922086/0.821810**(160k tone/noise)과 true peak **-21.5~-0.4/-0.6 dBFS**를 그대로 유지했다.
- **회귀 방지**: Rust `aac_trim_search_is_bounded_and_steps_down`가 target 통과 시 즉시 종료·targeted 스텝 공식·4회 소진 후 halving fallback·`AUDIO_AAC_TRIM_MAX_PROBES` 하드 상한·floor(0.25) 종료를 검증하고, `normalize_gain_and_limiter_contract_match_preview`가 새 상수와 128k 비트레이트 helper를 단언한다. `audio_mix_parity_evidence`는 capped 2케이스에 대해 1 MB 상한 준수·audio bitrate **<150k**·`audioTrim<1.0`·decoded/true peak **<0 dBFS**를 단언한다. TS `E3: audio mix parity contract…`에 `AUDIO_AAC_TRIM_MAX_PROBES`·`next_aac_trim()`·probe 루프 상한을 추가했다. `npm test` **103 passed / 0 failed**, `npm run build` 통과(index **467.41 kB / gzip 148.28 kB**), `cargo test studio::tests` **17 passed / 0 failed / 9 ignored**, parity 실렌더 **1 passed**.
- 한계(정직): 이번에도 4s 640×360 2채널 48kHz fixture 2개와 `cap_mb=1` 128k만 실측했다. halving fallback 분기는 두 fixture가 2번째 프로브에서 이미 target 아래로 내려가 실렌더로는 발동하지 않았고 단위 테스트로만 검증했다. trim은 납품 AAC 실측 기반이라 프리뷰에는 적용되지 않으며, 128k capped에서 16kHz tone/white noise의 내보내기 레벨이 preview보다 각각 약 1.50/3.20 dB 낮다(일반 8케이스는 trim 1.0). HE-AAC/다른 lossy 코덱·4채널 이상·4K/장시간·WebKitGTK 네이티브 경로는 미검증이다. true peak는 `ebur128=peak=true`의 4× oversampling 0.1 dB 반올림이며 LUFS 라우드니스 정규화가 아니다.

## HE-AAC 오디오 전용 MP4 분류·실렌더 실측 (2026-12-28 14:16~15:05 KST)

- **수정(fix-first)**: 실제 HE-AAC 오디오 전용 MP4(`ct_nero-heaac.mp4`, AAC HE-AAC 44.1kHz stereo, 비디오 스트림 0개)를 `studio_media_import`에 넣으면 `.mp4` 확장자만 보고 `StudioAssetKind::Video`로 등록되어 비디오 트랙의 `build_media_layer` 경로로 가고, 렌더는 존재하지 않는 비디오 스트림을 참조하게 됐다(수정 전 `he-aac-before.log`: `left: Video / right: Audio`). `probe_media()`가 실제 stream 목록에서 `has_video`를 추적하고 `effective_asset_kind(kind, has_video, has_audio)`로 비디오 확장자·무비디오·오디오 포함 컨테이너를 Audio로 재분류한다. `import_media_in`은 `probe.kind`를 저장하고, `render_core`의 `ResolvedMedia.kind`도 `probe.kind`를 써서 이미 Video/Media로 저장된 프로젝트도 빈 비디오 레이어 없이 오디오만 렌더한다.
- **실측 조건**: FFmpeg 공개 샘플 `https://samples.ffmpeg.org/A-codecs/AAC/ct_nero-heaac.mp4`를 `/mnt/ssd120/evidence/fullmoon-studio/fixtures/ct_nero-heaac.mp4`에 보관(SHA-256 `e1890d642f7703961caa4954d59d858d755248d6118cb42c7d15c90bdf8b26a4`, **163514 B**). ffprobe: AAC **HE-AAC** 44100 Hz stereo 63987 bps·19.951610s, 오디오 외 `data` 스트림 2개·비디오 스트림 없음. `he_aac_audio_only_mp4_evidence`가 실제 import → peak → 640×360@30 H.264 4s normalize 렌더 → ffprobe/ebur128/float-decode 실측을 수행했다.
- **실측 결과**: import `kind=audio`, width/height 0. HE-AAC 디코드 `astats` peak **1.528006(+3.68 dBFS)**(0 dBFS 초과), normalize gain **0.575914**(-4.80 dB). 최종 graph에 `volume=0.5759`·`aresample=192000,aeval=...` 4× limiter·post-limiter AAC trim 반영, `alimiter=`/`dynaudnorm=`/`sidechaincompress=` 0. pre-AAC sample peak **0.731375**(-2.72 dBFS)·true peak **-2.7 dBFS**, 출력 AAC-LC bitrate **164355 bps**·audio duration **4.000s**·size **91918 B**, decoded sample peak **-3.274 dBFS**·true peak **-3.3 dBFS**, `audioTrim=1.0`.
- **회귀 방지**: 순수 Rust `audio_only_video_container_classifies_as_audio`; real HE-AAC ignored `he_aac_audio_only_mp4_evidence`(fixture SHA-256·HE-AAC profile·import kind·normalize/limiter/trim·peaks·bitrate·duration 단언). `cargo test` **120 passed / 0 failed / 18 ignored**, `cargo test studio::tests` **18 passed / 0 failed / 10 ignored**, `npm test` **103 passed / 0 failed**, `npm run build` **95 modules / 467.41 kB·gzip 148.28 kB / 2.49s**. 실렌더 `he_aac_audio_only_mp4_evidence` 1 passed(6.31s).
- 한계(정직): HE-AAC **입력 1건**만 검증했고 출력 delivery는 기존 AAC-LC 160k(uncapped)다. HE-AAC 출력 인코딩·다른 lossy 코덱·4채널 이상·4K/장시간·WebKitGTK 경로는 여전히 미검증이며, AAC true-peak trim은 납품 AAC 실측 기반이라 preview에는 적용되지 않는다. 실측 소재는 공개 Nero HE-AAC 샘플이며 프로덕션/비밀값이 아니다. 공유 호스트의 타 레인 `cargo`/`ffmpeg`와 io pressure가 낮은 창에서 순차 실행했다.

## 프리뷰 AAC delivery-trim 적용·실측 (2026-12-28 15:16~15:50 KST)

- **수정(fix-first)**: `574b68d`·`3d9c489`·`b3ff743`까지 post-limiter AAC true-peak trim은 납품 렌더에만 적용되고 프리뷰에는 적용되지 않아, 고주파/노이즈에서 preview와 export 레벨이 최대 1.5~3.2 dB 어긋났다. `studio_preview_trim` native 커맨드와 `preview_trim_core`를 추가해 export와 같은 audio-only AAC probe(동일 normalize gain·soft-knee limiter·`-vn`·`ebur128=peak=true`·`next_aac_trim` 6-probe 상한)를 재사용하고, `capped`(128k/160k tier)와 audio-mix signature로 캐시 키를 잡는다. 180s 초과 타임라인·20s 타임아웃·무음 프로젝트는 unity(`probed=false`)로 안전 fallback한다. `StudioPreview`는 마스터 체인을 `input → WaveShaper limiter → GainNode(trim) → destination`으로 구성하고 600ms debounce·직렬화·32-entry 캐시로 중복 프로브를 막으며, UI에 `data-preview-trim`/`data-preview-capped`/`data-audio-trim`과 "AAC trim N×" 칩을 노출한다. `ClipStudio`는 export preset id를 끌어올려 프리뷰와 `ExportDialog`가 같은 capped tier를 공유한다. WebKitGTK 네이티브 `el.volume` 경로는 `gain × trim`으로 fold했다.
- **실측 조건**: 4s 48kHz stereo `tone16k-4s.wav`·`noise-4s.wav`를 640×360@30 H.264 + AAC-LC 160k(uncapped)·capped 128k 4케이스로 실제 렌더(`preview_trim_evidence`, ignored real test, 20.11s)하고, 같은 trim을 headless Chromium 프리뷰 하네스(`experiments/preview-trim-measure.mjs`, preview server 5932, dist 재빌드)에 주입해 WebAudio GainNode 적용 후 peak를 실측했다.
- **실측 결과(FFmpeg 4케이스)**: preview=export trim **0.922086**·true peak **-0.6 dBFS**(tone16k-160k, probe 1619ms), **0.821810**·**-0.6 dBFS**(noise-160k, 1577ms), **0.840952**·**-1.5 dBFS**(tone16k-128k capped, 1080ms), **0.691467**·**-0.8 dBFS**(noise-128k capped, 1253ms). 4케이스 모두 `trimsMatch=true`. 브라우저 프리뷰 실측: unity는 limiter 출력 peak **0.958234** → trim 후 **0.958234**(비율 **1.0**), capped-128k(seed 0.840952)는 **0.958234 → 0.805829**(비율 **0.840952**, trimGain 0.840952, UI `data-preview-trim=0.840952`·`data-preview-capped=1`·`data-audio-trim=0.840952`, 129024 samples), 콘솔 에러 0. limiter는 4× oversample·curve 8001pt/end 0.89로 유지.
- **회귀 방지**: Rust `preview_trim_contract_reuses_export_probe_and_bounds_work`가 180s 상한·20s 타임아웃·capped tier 키·`preview_trim_core`의 export-probe 재사용을 검증하고, ignored real `preview_trim_evidence`가 4케이스 trim 일치·`<0 dBFS` true peak·capped 128k를 단언한다. TS `E3: preview AAC trim probe is keyed by the audio mix and delivery tier`가 `previewAudioSignature`·`projectHasAudio`·MockCore seed·capped tier 계약을 검증한다. `cargo test` **121 passed / 0 failed / 19 ignored**, `cargo test studio::tests` **19 passed / 0 failed / 11 ignored**, 실렌더 `preview_trim_evidence` **1 passed**(20.11s), `npm test` **104 passed / 0 failed**, `npm run build` **95 modules / 470.32 kB·gzip 149.35 kB**.
- 한계(정직): 실측은 4s 2채널 48kHz fixture 4케이스(160k/128k capped)만이며, 180s 초과 타임라인은 이후 360s 상한·deadline-aware 부분 보존으로 수정하고 190s 실렌더를 실측했으며(아래 절), 360s 초과 타임라인·20s 예산 초과 실렌더·무음 프로젝트는 미실측이다. 브라우저 하네스는 headless Chromium에 native AAC probe가 없어 실제 FFmpeg 측정 trim을 MockCore seed로 소비했고(probe 자체는 Rust 실렌더로 측정), Tauri 풀 셸의 native IPC 왕복·WebKitGTK 네이티브 `el.volume` 경로는 미실행이다. HE-AAC 출력 인코딩·다른 lossy 코덱·4채널 이상·4K/장시간은 여전히 미검증이다. 600ms debounce 동안에는 직전 trim이 유지되며, 프로젝트 편집 직후 첫 재생은 probe 완료 전 unity로 시작할 수 있다.

## 멀티채널(quad/5.1/7.1) 다운믹스·normalize·리미터 정합 실측 (2026-12-28 18:31~19:10 KST)

- **수정(fix-first)**: `probe_media()`가 채널 수를 버리고 `analyze_audio_peak()`가 raw 채널별 peak를 측정했는데, export graph는 `aresample=48000,aformat=channel_layouts=stereo`로 먼저 스테레오 다운믹스한 뒤 공용 리미터를 거친다. 그래서 각 채널 0.5인 5.1 입력은 raw peak 0.5로 normalize gain **1.76**이 되어 실제 stereo downmix peak **1.207**이 리미터를 즉시 ceiling에 붙였고, 프리뷰 WebAudio도 quad/7.1 speaker downmix가 FFmpeg와 달랐으며 destination downmix가 리미터 **뒤**에 있었다. Rust는 `StudioAsset.channels`·`MediaProbe.channels`를 ffprobe 첫 audio stream `channels`로 저장하고, `has_ffmpeg_stereo_downmix(4|6|8)`일 때 `aformat=sample_fmts=fltp:channel_layouts=stereo,astats=metadata=0:reset=0`로 다운믹스 후 peak를 잰다. `.peaks` 캐시는 `.v2.peaks`로 버전업해 수정 전 raw-peak 캐시(예: 0.5)를 폐기하고, `StudioPeaks.channels`로 구 프로젝트의 누락 채널 수를 프리뷰에 backfill한다. TS는 `stereoDownmixTaps()`/`stereoDownmixPeak()`로 FFmpeg 기본 행렬(FL/FR 1.0, FC·서라운드 √½, LFE drop)을 공유하고 MockCore normalize도 같은 peak를 쓰며, `StudioPreview`는 `ChannelSplitter → gain taps → ChannelMerger(2) → clip gain → 공용 limiter` 순으로 다운믹스를 리미터 앞에 둔다. 채널 backfill 시 `[channels]` 의존성으로 WebAudio 그래프를 재구성한다.
- **실측 조건**: 4s 48kHz 24-bit `multich-{quad,51,71}-4s.wav`(모든 채널 0.5, 1kHz sine)를 만든다. FFmpeg 실렌더 4케이스(quad/5.1/7.1 unity + 5.1 normalize)는 ignored real `multichannel_downmix_limiter_evidence`가 import→peak→640×360@30 H.264+AAC 렌더→ffprobe/ebur128/float-decode까지 수행했다(36.27s). 브라우저는 headless Chromium 159에서 실제 앱(preview 5932, dist 재빌드)에 3개 WAV를 UI로 업로드해 3 layout × normalize off/on 6케이스를 재생·AnalyserNode로 실측했고(`multichannel-app-measure.mjs`), 별도 WebAudio topology harness로 before/after를 대조했다.
- **실측 결과(FFmpeg)**: 다운믹스 peak는 quad **0.853345**(이론 0.853553, -1.38 dBFS), 5.1 **1.206812**(이론 1.207107, +1.63 dBFS), 7.1 **1.560279**(이론 1.560660, +3.86 dBFS). 최종 출력은 quad pre-AAC **0.853607**→decoded **-1.13 dBFS**/true **-1.1 dBFS**(trim 1.0), 5.1 pre-AAC **0.892545**→**-0.62**/**-0.6 dBFS**(trim 1.0), 7.1 pre-AAC **0.822982**→**-0.96**/**-1.0 dBFS**(trim 0.922086). 5.1 normalize는 gain **0.729194**(수정 전 1.76 대비)·pre-AAC **0.880276**·true **-0.5 dBFS**로 4케이스 모두 `trimsMatch=true`다.
- **실측 결과(브라우저 프리뷰)**: 6/6 케이스 `limiterMatches=true`·`trimMatches=true`·콘솔 에러 0. unity limiter 출력 peak는 quad **0.853355**·5.1 **0.891827**·7.1 **0.895770**, normalize는 gain **1.031**/**0.729**/**0.564**로 limiter peak가 **0.880009**/**0.880008**/**0.880009**에 수렴했고 `data-audio-downmix` 4/6/8·`data-audio-trim` 1.000000을 노출했다. topology before/after에서 5.1 normalize는 수정 전 raw-peak 경로 **2.124** 대비 수정 후 **0.879795**로 내려왔다.
- **회귀 방지**: Rust `multichannel_peak_filter_matches_preview_contract`(4/6/8만 다운믹스 필터, 0/1/2/3/5/7/9/16 raw 유지)와 real ignored `multichannel_downmix_limiter_evidence`, TS `E3: quad/5.1/7.1 stereo downmix matches FFmpeg before the shared limiter`가 행렬 계수·LFE drop·normalize 이론값·Rust/preview 계약·`.v2.peaks`·채널 backfill을 검증한다. `cargo test` **122 passed / 0 failed / 20 ignored**, `cargo test studio::tests` **20 passed / 0 failed / 12 ignored**, 실렌더 1 passed, `npm test` **105 passed / 0 failed**, `npm run build` **95 modules / 472.29 kB·gzip 150.08 kB**.
- 한계(정직): 실측은 **quad/5.1/7.1(4/6/8ch)** 4s 48kHz 1kHz sine 3소재뿐이다. 3ch/5ch/7ch·임의 레이아웃·음성/음악/노이즈/장시간/4K는 미검증이며, 그런 채널 수는 안전하게 기존 raw per-channel peak로 fallback한다. WebAudio WaveShaper는 unity 5.1/7.1에서 0.8918/0.8958로 curve endpoint 0.89를 약 0.002~0.006 넘었는데 FFmpeg unity 5.1 pre-AAC도 0.8925로 유사하게 overshoot한다. 브라우저 하네스는 MockCore `studio_peaks`의 decode 채널 수를 쓰며 Tauri 풀 셸 native IPC·WebKitGTK 경로는 미실행이다.

## 120s+ 장시간 프리뷰 AAC delivery-trim 상한·타임아웃 실측 (2026-12-28 19:16~20:00 KST)

- **수정(fix-first)**: `d1c7b0d`까지 프리뷰 trim은 `AUDIO_PREVIEW_TRIM_MAX_DURATION = 180.0`이라 190s 타임라인은 probe 없이 즉시 unity(`probed=false`)로 fallback했고 export는 trim을 적용해 레벨이 어긋났다. 또 20s 예산 초과 시 `tokio::time::timeout`이 probe future 전체를 취소해 이미 측정한 trim과 targeted step까지 버리고 unity로 되돌아가는 경로가 있었다. 상한을 **360s**로 올리고 `compute_aac_audio_trim`에 `deadline: Option<Instant>`를 넘겨 export(`None`)는 전체 sweep, preview(`Some(now+20s)`)는 남은 시간을 probe/ebur 타임아웃으로 쓰고 예산 소진 시 `bounded_preview_trim`으로 (1) 이미 목표 이하로 통과한 측정 trim, (2) 마지막 측정이 초과면 0.96 safety factor가 적용된 targeted next step, (3) 최소 `AUDIO_AAC_TRIM_MIN`(0.25)을 보존한다. 각 단계가 timeout으로 future를 버리지 않고 `(trim, measured)`를 반환하며 `measured=true`일 때만 `probed=true`이고 outer guard는 20s+2s다.
- **실측 조건**: ensure_fixtures의 190s 48kHz stereo white noise(`anoisesrc=amplitude=0.25:seed=424242`, 36,480,078B) 클립 1개(volume 1.0, normalize on)를 320×320@15 H.264 + AAC로 실제 렌더하는 ignored real 테스트 `long_timeline_preview_trim_evidence`(42.42s)가 `preview_trim_core` 실시간 프로브(20s 예산) → 같은 프로젝트 export 실렌더 → ffprobe 해상도/길이·ebur128 true peak·trim 일치를 단언했다.
- **실측 결과**: preview `probed=true`·trim **0.749499**(**15,070ms**, 20s 예산 내), export trim **0.749499** → `trimsMatch=true`, 출력 **190.0s·320×320**·3,959,238B, decoded true peak **-0.8 dBFS**. 수정 전 180s 상한에서는 이 프로젝트가 unity(`probed=false`)로 즉시 fallback했으므로 preview/export가 불일치했을 경로다.
- **회귀 방지**: Rust `preview_trim_contract_reuses_export_probe_and_bounds_work`가 360s 상한·deadline 인자·outer guard 20s+2s를, `bounded_preview_trim_keeps_measured_or_targeted_trim`이 측정/targeted/floor 보존을 검증하고, ignored real `long_timeline_preview_trim_evidence`가 190s 실렌더를 단언한다. TS `studio-contract.test.ts`가 360s·`bounded_preview_trim`·`preview_probe_timeout`·`Some(deadline)`·`long-noise-190s.wav` 계약을 검증한다. `cargo test studio::tests` **21 passed / 0 failed / 13 ignored**, `cargo test` **123 passed / 0 failed / 21 ignored**, 실렌더 **1 passed**(42.42s), `npm test` **105 passed / 0 failed**, `npm run build` **95 modules / 472.29 kB·gzip 150.08 kB**.
- 한계(정직): 실측은 190s 320×320@15 단일 클립 white noise 1건뿐이며, **360s 초과** 타임라인·4K·다중 트랙 장시간·다른 소재·무음 프로젝트는 unity fallback이거나 미검증이다. 20s 예산 소진 시 부분 trim 보존은 단위 테스트로만 검증했고 장시간 실렌더에서 예산 초과를 실제로 유도하지는 않았다. 브라우저 프리뷰 WebAudio·Tauri native IPC·WebKitGTK 경로는 미실행이며, HE-AAC 출력 인코딩·다른 lossy 코덱은 여전히 미검증이다.

## 알려진 한계 (정직)

- **GPU 인코더**: Linux Intel VA-API H.264만 실측했다(uncapped: SSIM 0.996168·5.6s vs CPU 2-pass 39.2s / capped 720p: SSIM 0.988005 / capped 1080p 25MB: SSIM 0.996800·15.9s vs 소프트웨어 2-pass 40.2s). NVENC/AMF/QSV/VideoToolbox와 VA-API HEVC/AV1는 미검증이며, 상한 GPU 경로는 단일 패스 VBR(재시도 1회)이고 초과 시에만 소프트웨어 2-pass로 폴백한다.
- **브라우저 프리뷰 소재**: 64트랙 성능 벤치는 mock placeholder로 측정했지만, fit 경계는 실제 320×320 H.264 MP4를 UI 파일 입력으로 업로드(`blob:`, `readyState=4`)해 브라우저 디코딩과 픽셀 경계를 실측했다. 실제 대용량 미디어의 프리뷰 디코딩/스크럽 성능과 알파/투명 영상은 여전히 미검증이며, FFmpeg 렌더 경로는 별도 실클립으로 검증했다.
- **프리뷰 그래픽**: 16:9 자막 2줄·좌측 정렬 1개와 ♥ 스티커 1개, 9:16 자막 1개·★ 스티커 1개를 키프레임(위치/스케일/회전/opacity)·screen/lighten 블렌드·Mono/Vivid 색보정까지 실측했다. 프리뷰 CSS filter와 Rust `color_grade_chain`을 text/sticker에도 적용해 색보정 프리셋 수출 누락을 수정했다(체인 A/B 채도 75.67→0.00). overlay/multiply RGB 정합과 긴 한글/영문 자막 자동 줄바꿈은 위 실측 절에서 다뤘다. 줄바꿈 폭은 결정적 휴리스틱이라 폰트 셰이핑/커닝을 반영하지 않으며, RTL·임의 폰트·굵기 변화·3줄 이상·모든 텍스트 스타일 프리셋 조합·4K/장시간·동영상 다중 블렌드 레이어는 미검증이다.
- **프리뷰 크로마키**: FFmpeg limited-range Euclidean 거리·3×3 평균·similarity/blend ramp를 적용해 96×96 그리드 5조합에서 평균 Δ **6.83/4.78/6.66/3.77/1.50**(기존 56.37/28.04/93.00/143.59/2.94)로 줄였고, 실제 640×360 H.264/PNG에서 초록 비율 0.8069/0.8066→0.0000, non-dark 0.9973→0.1927/0.1921을 실측했다. 다만 3×3 평균은 `feConvolveMatrix`(~8fps) 대신 Gaussian `stdDeviation=1` 근사이고 SVG 중간 정밀도·커널 차이로 최대 Δ 33~218이 남는다. 첫 재생은 43fps 내외에서 시작해 약 4초 뒤 60fps가 되며, 임의 키 색·전체 파라미터 조합·4K/알파 영상·다중 레이어·장시간 FPS는 미검증이다.
- **프리뷰 페이드**: 실제 H.264·정지 이미지·자막·스티커에서 0.8s fadeIn/Out의 seek opacity를 실측했고 Inspector Effects 탭에서 모든 클립 종류가 편집할 수 있다. 재생 중 다중 페이드 레이어·2×/4×·역재생은 미검증이며, 오디오 페이드는 아래 오디오 항목에서 gain으로 실측했다.
- **프리뷰 오디오**: 실제 48kHz stereo PCM WAV 8.0s/4.0s 2클립에서 재생·1×/2×/4× 셔틀·정지/seek·fade gain·ducking을 실측했다. 클립 gain >1은 GainNode로 적용되며(실측 0.5/1/2→peak 0.125/0.250/0.500), FLAC/OGG/M4A(AAC) 3클립 동시 재생에서는 mute voice 제외·2×/4× rate·fade/ducking을 실측했다(수정 후 bed 0.625/1.000·unmute 0.175/0.280/1.000·peak 0.0700/0.0711/0.2557). 압축 포맷 역재생 셔틀, 3개 초과 동시 재생, 실제 출력 장치 지연은 미검증이다. 더킹·normalize는 2026-12-28 07:09 절에서 프리뷰↔FFmpeg 결정적 계약(0.28)으로 통일했고, 2026-12-28 08:16 절에서 normalize를 peak 기반(0.90·0.25~4.0×)으로 바꾸고 프리뷰 WaveShaper와 FFmpeg `aeval`에 같은 soft-knee 리미터를 적용했고, 2026-12-28 10:16 절에서 normalize target 0.88·knee 0.88·ceiling 0.89로 낮춰 실제 160k AAC 8케이스의 최종 디코드 sample/true peak가 모두 0 dBFS 아래임을 확인했다. 고주파·노이즈성 소재는 2026-12-28 10:46 절에서 4× oversampling·AAC PNS/TNS 비활성으로 일부 개선했고, 2026-12-28 12:01 절에서 export 전용 audio-only AAC true-peak probe와 post-limiter trim을 추가해 160k 16kHz tone/white noise 최종 디코드 true peak를 모두 **-0.6 dBFS**로 낮췄다(trim 0.922086/0.821810). 이 trim은 2026-12-28 15:16 절에서 `studio_preview_trim`으로 프리뷰 WebAudio 체인에도 적용해 FFmpeg trim과 preview GainNode 비율 일치를 실측했고, 2026-12-28 12:46 절에서 128k capped 16kHz tone/white noise도 실제 2-pass capped export로 검증했지만(trim 0.840952/0.691467·true peak -1.5/-0.8 dBFS) HE-AAC **입력 1건**은 2026-12-28 14:16 절에서 실제 디코드·AAC-LC 재렌더까지 검증했다. quad/5.1/7.1(4/6/8ch)은 2026-12-28 18:31 절에서 다운믹스·normalize·리미터·프리뷰까지 실측했고, HE-AAC 출력 인코딩·다른 lossy 코덱·기타 멀티채널 레이아웃(3/5/7ch 등)·4K/장시간·Tauri 풀 셸 native IPC·WebKitGTK 네이티브 `el.volume` 경로(공용 리미터 미적용)는 잔여 한계다.
- **프리뷰 영상 내장 오디오**: 브라우저 import가 모든 video를 오디오 보유로 표기하던 문제를 `captureStream()`·`mozHasAudio`·`audioTracks` 트랙 판정으로 수정해 무음 `green.mp4`의 `<audio>` 마운트·0.28 ducking을 제거했다(bed 0.280→1.000·meter 128%→100%). 실제 H.264+AAC `clip_a.mp4`는 readyState 4·2×/4× rate 2/4·peak 0.1297로 재생됐다. 4× A/V currentTime 차이는 0.158~0.196s에서 2026-12-28 00:12 KST 절의 paired-audio 기준 동기화로 3회 **0.076/0.087/0.094s**·영상 seek 0으로 줄었다. 역재생·16×·장시간 재생·실제 출력 장치 지연은 미검증이며, Tauri WebKitGTK는 2026-12-28 02:46 절에서 VP8 WebM 프록시로 프리뷰 오디오 경로만 실측·수정했다(H.264/AAC WebKitGTK 직접 디코딩은 미검증).
- **연속 탐색 A/V 동기**: 실제 5.0s H.264+AAC `clip_a.mp4`에서 120ms 간격 2.45→3.12s 연속 탐색 3회를 실측해 음성→영상 seek 0.2/2.8/0.4ms·`|v-a|>0.5s` 0/313·최종 A/V 차 0/0.004/0.0008s·최종 target lag 0.064/0.078/0.067s를 확인했다. 탐색 자체의 디코드 지연으로 seek 완료 직후 target보다 최대 0.534s 뒤처질 수 있고, 4K·긴 GOP·다중 내장 오디오·역재생·16×·Tauri WebKitGTK는 미검증이다(WebKitGTK는 02:46 절의 재생 경로만 실측).
- **배경 블러**: 실제 H.264 1개·9:16에서 배경 비디오 시간/rate/play 동기화와 fade opacity를, 단색 PNG 4종에서 CSS/Rust 색보정·alpha를 실측했다(채널 평균 Δ 2.42·최대 6). 비균일 16:9 스트라이프와 `clip_a.mp4` 1프레임에서 preview↔FFmpeg 기하(1.16× 크롭)와 짧은 변 비례 blur를 맞춰 상단 밴드 Δ 52.12→1.81, H.264 Δ 15.87→0.48로 줄였다(위 절). CSS Gaussian과 `boxblur=24:2` 2-pass box 커널은 모양이 달라 엣지 Δ 2~7이 남고, 720×1280 실렌더·2×/4×·역재생·3개 이상 레이어·재생 중 동영상 배경 색보정·블렌드 조합·4K는 미검증이다.
- **장시간 타임라인**: Inspector 최대 3600s 클립으로 1시간 타임라인을 만들어 눈금 span을 가상화했고(1802→18개, 최대 확대 3603→13개), 트랜스포트·눈금·클립 aria-label·선택 칩·Inspector 시작/끝·스테이지 코너·마커 툴팁을 60분 이상 `H:MM:SS`로 통일했다(2시간 타임라인 실측). 소수부는 표시 정밀도로 반올림해 `59:59.98` 같은 절단 오차를 없앴다(3599.99→`59:59.99`, 3599.999→`1:00:00.00`). 여러 클립으로 1시간을 넘기는 타임라인·10시간 같은 장시간·WebKitGTK 타임라인 성능은 미검증이다.
- **프레임 스텝/스크럽**: 실제 60fps H.264에서 paused Next/Prev 스텝·9:16 배경 동기화를, 30fps H.264에서 1×/2×/4× forward·reverse 60fps 셔틀을 실측했다. 이 중 reverse는 currentTime 추종만 본 것이어서 2026-12-28 02:16 절에서 실제 표시 프레임 기준으로 다시 실측했고, 4× 클립×4× 셔틀(16×)은 2026-12-28 03:31 절에서 실제 표시 프레임 기준으로 실측했다. 4K 소재 스크럽 프레임률은 미검증이다.
- **재생 fps**: 64트랙·256클립 stress fixture에서 불투명 오클루전 컬링 후 play **60.0fps**(3/3회, >50ms 0프레임, 최대 16.8ms)를 실측했다. 다만 이 fixture는 상단 영상 트랙이 하위 트랙을 완전히 덮는 구성이라 컬링 효과가 크다. 반투명·블렌드·키프레임·부분 화면·알파 이미지/WebM·MOV·스테이지 비율이 다른 영상이 겹치는 장면은 컬링하지 않으므로 다수 레이어가 동시에 실제 디코딩되는 최악 조건은 미검증이다.
- **FFmpeg 실측 소재**: 4K60 0.75s~최장 30s(5s 합성 클립 반복)까지 합성 클립 기준이다. 실사 영상·수 분 이상 타임라인의 소요 시간·용량 수렴은 미검증(190s 320×320@15 1건은 아래 120s+ 장시간 프리뷰 trim 절에서 실측).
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
- 연속 탐색 A/V 동기: `seek-sync-before.json`, `seek-sync-debug.json`, `seek-sync-after.json`, `seek-sync-av-regression.json`, `seek-sync-play.json`, `seek-sync-npm-test.log`, `seek-sync-npm-build.log`
- 역재생 셔틀: `reverse-shuttle-before.json`, `reverse-shuttle-after.json`, `reverse-shuttle-forward-regression.json`, `reverse-shuttle-play.json`, `reverse-shuttle-npm-test.log`, `reverse-shuttle-npm-build.log`
- 장시간 타임코드: `longtimeline-before.json`, `longtimeline-after.json`, `longtimecode-before.json`, `longtimecode-after.json`, `hourreadout-before.json`, `hourreadout-after.json`
- 장시간 반올림: `hourround-before.json`, `hourround-after.json`
- 이모지 캡션 줄바꿈: `emojiwrap-before.json`, `emojiwrap-after.json`
- 오디오 더킹·노멀라이즈 정합: `mix-parity-before.json`, `mix-parity-ffmpeg.json`, `mix-parity-preview.json`, `mix-parity-play.json`, `mix-parity-npm-test.log`, `mix-parity-npm-build.log`, `mix-parity-cargo-unit.log`, `mix-parity-cargo-evidence.log`, `outputs/mix-parity-*.{mp4,filter.txt}`
- 동적 레벨링·리미터 정합: `dynamic-audio-preview.json`, `dynamic-audio-preview-before.json`, `dynamic-audio-preview.log`, `dynamic-audio-npm-test.log`, `dynamic-audio-npm-build.log`, `dynamic-audio-cargo-unit.log`, `dynamic-audio-parity.log`, `mix-parity-ffmpeg.json`, `outputs/mix-parity-*.{mp4,filter.txt}`, `experiments/dynamic-audio-measure.mjs`
- 스테레오 per-channel peak: `stereo-peak-before.json`, `stereo-peak-preview.log`, `stereo-peak-parity.log`, `stereo-peak-cargo-unit.log`, `stereo-peak-npm-test.log`, `stereo-peak-npm-build.log`, `fixtures/stereo-antiphase-4s.wav`, `dynamic-audio-preview.json`, `mix-parity-ffmpeg.json`, `experiments/dynamic-audio-measure.mjs`
- AAC 헤드룸·디코드 true-peak: `aac-headroom-npm-test.log`, `aac-headroom-npm-build.log`, `aac-headroom-preview-run.log`, `aac-headroom-preview.json`, `dynamic-audio-preview.json`, `mix-parity-ffmpeg.json`, `experiments/dynamic-audio-measure.mjs`
- 고주파·노이즈 AAC 리미터: `hf-limiter-npm-test.log`, `hf-limiter-npm-build.log`, `hf-limiter-cargo-unit.log`, `hf-limiter-parity.log`, `hf-limiter-preview.json`, `hf-limiter-preview.log`, `fixtures/tone16k-4s.wav`, `fixtures/noise-4s.wav`, `mix-parity-ffmpeg.json`
- AAC true-peak preflight trim: `aac-trim-before.json`, `aac-trim-npm-test.log`, `aac-trim-npm-build.log`, `aac-trim-cargo-unit.log`, `aac-trim-parity.log`, `mix-parity-ffmpeg.json`, `outputs/mix-parity-*.{mp4,filter.txt}`, `fixtures/tone16k-4s.wav`, `fixtures/noise-4s.wav`
- AAC 128k capped true-peak trim: `aac-128k-parity.log`, `aac-128k-npm-test.log`, `aac-128k-npm-build.log`, `mix-parity-ffmpeg.json`, `outputs/mix-parity-{tone16k,noise}-capped-128k.{mp4,filter.txt}`
- HE-AAC 오디오 전용 MP4 1건: `he-aac-before.log`, `he-aac-unit.log`, `he-aac-cargo-studio.log`, `he-aac-render.log`, `he-aac-render.json`, `he-aac-cargo-full.log`, `he-aac-npm-test.log`, `he-aac-npm-build.log`, `fixtures/ct_nero-heaac.mp4`, `outputs/he-aac-4s.{mp4,filter.txt}`
- 프리뷰 AAC delivery-trim: `preview-trim-evidence.json`, `preview-trim-preview.json`, `preview-trim-preview.log`, `preview-trim-render.log`, `preview-trim-cargo-unit.log`, `preview-trim-cargo-full.log`, `preview-trim-npm-test.log`, `preview-trim-npm-build.log`, `outputs/preview-trim-*.mp4`, `experiments/preview-trim-measure.mjs`
- 멀티채널 다운믹스·리미터: `multichannel-cargo-unit.log`, `multichannel-cargo-full.log`, `multichannel-npm-test.log`, `multichannel-npm-build.log`, `multichannel-render.log`, `multichannel-downmix-evidence.json`, `multichannel-downmix-topology.json`, `multichannel-topology.log`, `multichannel-preview.json`, `multichannel-app-measure.log`, `outputs/multichannel-*.{mp4,filter.txt}`, `fixtures/multich-{quad,51,71}-4s.wav`, `experiments/multichannel-{downmix-topology,app-measure}.mjs`
- 장시간 프리뷰 AAC trim: `long-timeline-cargo-unit.log`, `long-timeline-cargo-full.log`, `long-timeline-npm-test.log`, `long-timeline-npm-build.log`, `long-timeline-render.log`, `long-timeline-preview-trim.json`, `outputs/long-timeline-190s.mp4`, `fixtures/long-noise-190s.wav`
- 실험/디버그: `experiments/` (증거 전용, 저장소에 포함하지 않음)


## Pro NLE UI 전면 리디자인 (2026-12-28)

오너 지시(`/mnt/ssd120/evidence/fullmoon-studio/UI_REDESIGN_BRIEF.md`)에 따라 `.studio-shell` 내부만 자체 Studio 디자인 언어로 전면 재작성했다. 런처 전역 토큰·컴포넌트·스타일은 변경하지 않았고, Studio 기능·단축키·i18n·계약 테스트는 그대로 유지했다.

### 변경 요약
- **팔레트**: Light Studio Alabaster(`#DFE1E6` 배경 / `#F9F9FB` 패널 / `#F2F3F6` 헤더 / `#ECEEF2` 웰, cobalt `#2563EB`), Dark Studio Graphite(`#0E0F12` / `#17181C` / `#1D1F24` / `#121317`, blue `#3B82F6`). `--accent-wash` 제거, 체커보드 제거.
- **도킹 레이아웃**: `.studio-workspace` `gap:1px; padding:0`, 도킹 패널 `border:0; border-radius:0; box-shadow:none`, 상단바 44px, 프리뷰 서라운드 다크 고정(`#1A1B1F` 라이트 / `#0D0E11` 다크), 인스펙터 섹션은 1px 하단 디바이더만 사용.
- **컨트롤/타이포**: 11–12px 본문(눈금·배지 10px 하한), 16px tabular timecode, 커스텀 range(3px 트랙 / 12px 썸), 8px 씬 스크롤바, quiet hover 120ms.
- **타임라인**: 48px 트랙 행 + 3px 컬러 스트립 + 248px 헤더 + 22×26px 트랙 버튼, 하단 정렬 눈금(4px/10px, 최대 줌에서 5초 라벨), 1.5px 붉은 플레이헤드 + 11×9 펜타곤 캡(0:00에서 헤더 스플리터에 가리지 않도록 nudge) + 글로우, 마커는 앰버(빨강은 플레이헤드 전용).
- **클립**: 의미색 3px 상단 바, 라이트 클립 채움 강화(`#DCE7FC`/`#E3E4FD`/`#FAEBD5`/`#FBDDE6`/`#D8EFEC`), 2px cobalt 선택 링 + 1px 내부 링 + 16% white lift, 11px 메타 + 필드형 배지 필, 오디오 클립은 라벨 칩 배경 + 웨이브 opacity 0.42, 상·하단 하이라이트.
- **기타**: 미정의 `.studio-audio-strip`/`.studio-meter`/`.studio-media-info em` 스타일링(중복 드래그 힌트 제거), 저사양 토글 cobalt, `StudioTimeline.tsx`(HEADER_W 248, 캡 nudge), `cache.ts`(ruler major 5s@max zoom), 계약 테스트 ROW_H 48 단언.

### 검증 (실측)
- `npm test`: **105 pass / 0 fail** (`ui-redesign-npm-test.log`)
- `npm run build`(`tsc --noEmit && vite build`): 통과 — JS `index-G9KbOFCj.js` 472.26 kB(gzip 150.10 kB), CSS `index-LWteMhwI.css` 148.29 kB(gzip 25.18 kB) (`ui-redesign-npm-build.log`)
- 헤드리스 UI 증거(최종 23:37 KST, `ui-redesign-evidence-final.log` / `studio-ui-final-summary.json`): **스크린샷 10장 재캡처**, **WCAG AA 위반 0건**(다크 최소 5.03:1, 라이트 최소 4.67:1, unparsed 0, 런타임 에러 0). `bench/studio-contrast-final.json` 갱신.
- 계산 스타일 프로브(`ui-redesign-style-probe.log`): 상단바 44px, workspace gap 1px/padding 0/bgImage none, 패널 border 0·radius 0·shadow none, stage surround `rgb(26,27,31)`(라이트)/`rgb(13,14,17)`(다크), 트랙 헤더 48px·폭 248px, 클립 radius 4px·상단 바 3px·선택 2px 링+1px 내부 링, 눈금 4/10px, 플레이헤드 1.5px+캡 11×9·capNudge 5px, 마커 앰버, 오디오 스트립 22px/11px/미터 5px, range appearance none·트랙 3px·썸 12px, 폰트 10/11/12/16px.
- 64트랙/256클립 벤치(21:59 전체 실행 `studio-evidence-summary.json`, 동일 ROW_H 48·가상화 코드): settled 60.6fps / scroll 50.1fps / play 60fps(2.77s 진행) / zoom 59.5fps, 8/64 트랙·24클립만 DOM 렌더, addTrack 32.4ms. 최종 CSS 폴리시 후 전체 벤치 재실행은 호스트 `io some avg10` 부하 게이트(9.7–26, 4코어 load 4–20)로 건너뛰고, UI 캡처·WCAG만 재실행했다.

### Claude 디자인 자문
- BEFORE: `claude-design-advise` 호출 2회 시도(opus-5.6 overload, opus-5.5 빈 응답) — 실패 헤더만 `ui-redesign-advise-before.txt`에 기록됨.
- AFTER: `ui-redesign-advise-after.txt`(sonnet-5.5, 21:59 1차 스크린샷 검수)에서 지적된 5대 이슈(오디오 라벨/웨이브폼, 플레이헤드 캡·마커 충돌, 미정의 오디오 미터, 라이트 클립 대비/선택, 232px 헤더·희소 눈금)를 반영.
- FINAL: `ui-redesign-advise-final.txt`(sonnet-5.5, 23:29 최종 스크린샷 검수) — 블로킹 결함 없음. 비블로킹 지적 중 라이트 선택 클립 lift(84% mix)와 트랙 버튼 아이콘 대비(text-2)를 추가 반영하고 23:37 스크린샷을 재캡처했다. snap/crossfade 중복 제거는 좁은 폭에서 접근성 저하를 막기 위해 보류.

### 한계
- 자동 WCAG·스크린샷·계산 스타일 검증과 Claude API 검수만 수행했고, 오너의 수동 시각 검수는 미수행.
- Linux/Chromium headless만 검증(WebKit/Firefox, Windows/macOS 미검증).
- 인스펙터 하단 부분행은 씬 스크롤바로 처리했고 페이드 마스크는 적용하지 않았다. 인스펙터 수치 스크러버 입력 등 추가 폴리시는 후속 과제.

### 경계 수정: 컷 위치 키프레임 보존 (2026-12-29)

- `splitClipAt`이 컷 위치(`local`)와 정확히 같은 키프레임을 양쪽 필터(`< local`, `> local`)에서 모두 누락하던 경계 버그를 수정했다. 이제 컷 경계 키프레임은 왼쪽 마지막 프레임(`at = local`)과 오른쪽 첫 프레임(`at = 0`, 새 id)에 모두 보존되어 컷 전후 transform(스케일/위치/회전/opacity)이 연속된다. 그 외 키프레임은 기존처럼 한쪽에만 남는다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **50/50 pass**(신규 `E3: split exactly on a keyframe keeps the boundary keyframe on both halves` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/keyframe-split-unit.log`, `keyframe-split-tsc.log`.

### 경계 수정: 트림 시작점 재확장 시 숨겨진 소스 복원 (2026-12-29)

- 미디어/오디오 클립의 시작점을 트림한 뒤 왼쪽으로 다시 늘리면, 숨겨진 소스(`sourceStart` 이전 구간)를 복원하지 않고 꼬리 `freeze`를 늘려 콘텐츠가 밀리고 끝 프레임이 고정되던 경계 버그를 수정했다. 이제 재확장 시 `sourceStart`를 줄이고 `sourceSpan`을 늘려 원래 소스를 드러내며, 미디어 시작(`sourceStart=0`)이나 타임라인 0에서 멈춘다. 실제 꼬리 freeze는 그대로 보존된다. `time`이 non-finite면 no-op.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **51/51 pass**(신규 `E3: re-extending a trimmed in-point...` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/trim-start-unit.log`, `trim-start-tsc.log`.

### 경계 수정: 최소 클립 길이 스플릿 경계 + non-finite 컷 가드 (2026-12-29)

- `splitClipAt`이 좌/우 결과가 정확히 `MIN_CLIP_SEC(0.1s)`가 되는 컷(예: 0.2s 클립 정중앙, 5s 클립의 ±0.1s 지점)을 `<=`/`>=` 비교로 거부하던 경계를 수정했다. `MIN_CLIP_SEC`는 `normalizeProject`·`trimClip`에서 포함 하한이므로 스플릿도 허용한다(0.09s처럼 미만이면 거부). 함께 `at`이 NaN/±Infinity면 클립을 0.1s로 붕괴시키던 문제를 no-op으로 가드했다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **52/52 pass**(신규 `E3: split accepts halves exactly at MIN_CLIP_SEC...` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/split-min-boundary-unit.log`, `split-min-boundary-tsc.log`.

### 경계 수정: 마커 시간 경계 정규화 (2026-12-29)

- `addMarker(NaN/Infinity)`와 `createProjectFromClip` 소스 이벤트의 누락/비유한 `offsetS`, 저장 프로젝트의 손상된 마커가 그대로 들어와 `projectDuration`/`timelineLength`를 NaN으로 오염시키고 마커를 NaN 좌표에 마운트하던 경계를 수정했다. 이제 `addMarker`·`normalizeProject`가 마커 시간을 유한·비음수(0 이상)로 정규화하고 빈 라벨을 `"Marker"`로 보정하며 시간순 정렬한다. `projectDuration`도 비유한 클립/마커 값을 무시한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **53/53 pass**(신규 `E1: marker times are sanitized...` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/marker-boundary-unit.log`, `marker-boundary-tsc.log`.

### 경계 수정: 비유한 키프레임 시각 거부 (2026-12-29)

- `addKeyframeAt`에 `NaN`/`±Infinity` 시각이 들어오면 기존 키프레임 배열에 `at: NaN` 키프레임을 추가하고 가짜 매치 id를 반환하던 경계를 수정했다. 이제 비유한 시각은 `{ keyframeId: null }` no-op으로 거부하고 키프레임 시각은 유한값으로 유지된다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **54/54 pass**(신규 `E3: non-finite keyframe times are rejected instead of persisting NaN` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/keyframe-nonfinite-unit.log`, `keyframe-nonfinite-tsc.log`.

### 경계 수정: 비유한 소스 범위 정규화 (2026-12-29)

- `normalizeProject`가 `sourceStart`/`sourceSpan`의 `NaN`/`±Infinity`(저장 JSON에서는 `null`)를 방치해 트림·분할·미리보기 탐색으로 오염이 전파되던 경계를 수정했다. 이제 `sourceStart`는 유한·비음수로, `sourceSpan`은 비유한/음수일 때 클립의 재생 가능 길이(`(duration - freeze) × speed`)로 복구되어 저장 프로젝트와 런타임 추가 경로 모두 안전하다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **55/55 pass**(신규 `E1: non-finite source ranges are normalized before they can poison edits` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/source-range-unit.log`, `source-range-tsc.log`.

### 경계 수정: 비유한 속도·프리즈 요청 무시 (2026-12-29)

- `changeClipSpeed`/`setClipFreeze`에 `NaN`/`±Infinity`가 들어오면 `clamp`가 `NaN`을 반환해 클립 길이가 `MIN_CLIP_SEC(0.1s)`로 붕괴하던 경계를 수정했다. 이제 비유한 요청은 원본 프로젝트를 그대로 반환하는 no-op이며, 유한 경계값(예: 4× 속도)은 기존처럼 정상 적용된다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **56/56 pass**(신규 `E3: non-finite speed and freeze inputs are no-ops instead of collapsing the clip` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/effect-nonfinite-unit.log`, `effect-nonfinite-tsc.log`.

### E4 마감: 정지 오디오 미터 바닥값 + 룰러·트랜스포트·클립 타임코드 통일 (2026-12-29)

- 정지(READY) 상태에서는 플레이헤드 아래 정적 클립 게인을 읽지 않고 `0% / -inf` 무신호 바닥값을 표시하며, 재생 중에만 활성 클립 게인·정규화 피크(`audioGainAt`)를 반영한다. 회귀 방지용 `audioMeterLevel` 계약을 추가했다.
- 룰러·트랜스포트·클립/마커 메타의 위치 표기를 `M:SS.xx` / `H:MM:SS.xx` 언패드 백분초 형식으로 통일하고, `studio-evidence.mjs`의 `parseTimecode` 호환을 단위 테스트로 고정했다. 클립 길이는 위치가 아니므로 초 단위를 유지한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **59/59 pass**, `npm test` **115/115 pass**, `tsc --noEmit` 통과, `npm run build` 통과(프론트엔드만). 로그: `/mnt/ssd120/evidence/fullmoon-studio/e4-meter-timecode-unit.log`, `e4-meter-timecode-npm-test.log`, `e4-meter-timecode-tsc.log`, `e4-meter-timecode-build.log`.

### 경계 수정: 비유한 클립 이동 좌표 무시 (2026-12-29)

- `moveClip`에 `NaN`/`±Infinity` 시작 좌표가 들어오면 `Math.max(0, start)` → `normalizeProject`가 클립을 0초(타깃 트랙을 지정한 경우 해당 트랙 0초)로 순간이동시키던 경계를 수정했다. 이제 비유한 이동 요청은 원본 프로젝트를 그대로 반환하는 no-op이며, 유한 이동과 음수 시작의 0초 클램프는 유지된다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **60/60 pass**(신규 `E3: non-finite clip moves are no-ops instead of teleporting to zero` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/move-nonfinite-unit.log`, `move-nonfinite-tsc.log`.

### 경계 수정: 누락·비유한 임포트 클립 길이 메타데이터 정규화 (2026-12-29)

- `createProjectFromClip`이 소스 클립의 `durationSec`에 `NaN`/`±Infinity`가 들어오면 `Math.max(0.5, …)`를 그대로 통과시켜 자산 `durationSec`이 비유한 값이 되고 클립 길이와 어긋나던 경계를 수정했다. 이제 누락·비유한 길이는 기본 30초로 폴백하며, 유한 길이는 기존 0.5초 하한을 유지한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **61/61 pass**(신규 `E1: missing or non-finite imported clip durations fall back to safe asset metadata` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/import-duration-unit.log`, `import-duration-tsc.log`.

### 경계 수정: 꼬리 프리즈 안으로 시작점 트림 시 실제 소스 끝 보존 (2026-12-29)

- 미디어/오디오 클립의 시작점을 꼬리 `freeze` 구간 안으로 트림하면 `sourceStart`가 실제 소스 끝(`sourceStart + sourceSpan`)을 넘어가고, 이후 머리를 다시 늘릴 때 존재하지 않는 소스가 드러나 `sourceSpan`이 원본보다 커지던 경계를 수정했다. 이제 시작점 트림은 `sourceStart`를 실제 소스 끝에서 멈춘다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **62/62 pass**(신규 `E3: trimming the in-point into a tail freeze preserves the real source end` 포함), `npm test` **118/118 pass**, `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/trim-freeze-unit.log`, `trim-freeze-npm-test.log`, `trim-freeze-tsc.log`.

### 경계 수정: 꼬리 프리즈 클립 아웃포인트 트림 시 프리즈 우선 축소 (2026-12-29)

- 미디어/오디오 클립의 아웃포인트를 꼬리 `freeze` 구간 안으로 줄이면 `sourceSpan`을 먼저 깎고 `freeze`를 유지해, 실제로는 소스 프레임이 사라지고 마지막 프레임이 고정되던 경계를 수정했다. 이제 아웃포인트 트림은 `freeze`를 먼저 줄이고, 소스 구간 안으로 들어가면 `freeze`를 0으로 만든 뒤 `sourceSpan`을 줄인다. 아웃포인트를 다시 늘리면 원래 `freeze`가 복원된다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **63/63 pass**(신규 `E3: trimming the out-point inside a tail freeze shortens freeze before source` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/trim-out-freeze-unit.log`, `trim-out-freeze-tsc.log`.

### 경계 수정: 비유한 키프레임 업데이트 거부 (2026-12-29)

- `updateKeyframe`에 `NaN` 등 비유한 수치가 들어오면 `clamp(NaN)`이 그대로 NaN을 반환하고 `normalizeProject`가 키프레임을 정제하지 않아 `transformAt`이 NaN transform을 만들던 경계를 수정했다. 이제 `at`/`posX`/`posY`/`scale`/`rotation`/`opacity`의 비유한 패치는 원본 프로젝트를 반환하는 no-op이며, 유한 값은 기존 범위 클램프를 유지한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **64/64 pass**(신규 `E3: non-finite keyframe updates are no-ops instead of persisting NaN` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/kf-update-nonfinite-unit.log`, `kf-update-nonfinite-tsc.log`.

### 경계 수정: 저장·임포트 키프레임 정규화 (2026-12-29)

- `normalizeProject`가 `clip.keyframes`를 정제하지 않아 저장/임포트된 비유한 `at`(JSON에서는 `null`) 또는 범위 밖 transform이 `transformAt`의 NaN transform으로 전파되던 경계를 수정했다. 이제 비유한 `at` 엔트리는 제거하고, 유효한 키프레임은 `duration` 범위로 클램프·정렬하며, 비유한 transform 필드는 클립 기본값으로 폴백하고 범위를 제한한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **65/65 pass**(신규 `E1: persisted keyframes are sanitized, clamped and sorted before transform use` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/kf-normalize-unit.log`, `kf-normalize-tsc.log`.

### 경계 수정: 시킹 중 오디오를 비디오 싱크 클록으로 사용 금지 (2026-12-29)

- `previewVideoSyncDecision`의 `useAudioClock` 판정이 `audioSeeking`을 확인하지 않아, 시킹 중 오디오의 stale/requested 시간이 전달되면 이를 비디오 동기 클록으로 채택해 `syncTarget`을 잘못 이끌던 경계를 수정했다. 이제 `audioSeeking`이 true이면 해당 `audioTime`을 무시하고 `input.target`을 사용한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **66/66 pass**(신규 `E3: a seeking audio element is never used as the video sync clock` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/preview-seeking-audio-unit.log`, `preview-seeking-audio-tsc.log`.

### 경계 수정: 타임라인 가상화 윈도우의 비유한 레이아웃 입력 방어 (2026-12-29)

- `virtualTrackWindow`가 비유한 `scrollTop`(또는 `viewportHeight`/`rowHeight`/`total`/`overscan`)을 받으면 `start`/`end`/`rendered`가 NaN으로 오염되어 `project.tracks.slice(NaN, NaN)`이 트랙을 하나도 마운트하지 않고 "NaN/64" 표기를 내던 경계를 수정했다. 이제 스크롤/뷰포트/행 높이는 유한값으로 정제하고(비유한 스크롤은 0으로 폴백), 음수·비유한 overscan은 0으로 클램프해 화면 밖 행이 창에서 밀려나지 않게 하며, `visibleTrackRange`도 같은 보호를 물려받는다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **67/67 pass**(신규 `E2b: timeline virtual window survives non-finite layout reads` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/vtrack-window-unit.log`, `vtrack-window-tsc.log`.

### 경계 수정: 자기장 스냅의 비유한 후보·임계값·플레이헤드 방어 (2026-12-29)

- `snapTime`이 비유한 `candidate`(NaN/±Infinity)를 받으면 `Math.max(0, NaN)`이 NaN을 그대로 반환해 클립 시작 시각으로 NaN이 유출되던 경계를 수정했다. 이제 비유한 후보는 타임라인 원점(0)에 스냅 없음으로 귀결되고, 비유한 `thresholdSec`(pps가 0으로 읽힐 때 `8 / pps`가 Infinity가 되는 경우 포함)은 스냅을 꺼서 타임라인 전체의 임의 에지로 끌려가지 않는다. `snapCandidates`도 비유한 플레이헤드·클립 에지·마커 시각을 후보에서 제외한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **68/68 pass**(신규 `E3: magnetic snap rejects non-finite candidates, thresholds and playheads` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/snap-guard-unit.log`, `snap-guard-tsc.log`.

### 경계 수정: 저장/임포트된 크로마키 설정 정규화 (2026-12-29)

- `normalizeProject`가 `clip.chromaKey`를 전혀 정규화하지 않아, (1) 크로마키 블록이 없는 구버전/수기 편집 JSON을 열면 프리뷰의 `clip.chromaKey.enabled` 접근이 예외로 죽고, (2) JSON에서 `null`로 직렬화된 NaN/범위 밖 similarity·blend가 SVG `feComponentTransfer`의 `slope`/`intercept`에 "NaN" 문자열로 들어가 키 필터 전체를 무효화했으며, (3) `#0f0` 같은 CSS 단축 hex가 다른 색상으로 파싱되던 경계를 수정했다. 이제 `normalizeProject`가 enabled/color/similarity(0.01–0.8, NaN은 0.28)/blend(0–1, NaN은 0.08)를 정규화하고, `normalizeChromaColor`가 3·4자리 hex를 6자리로 확장하며 잘못된 색은 기본 그린으로 폴백한다. `chromaKeyRamp`도 NaN 입력에서 기본값으로 폴백한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **69/69 pass**(신규 `E3: persisted chroma-key settings are normalized before the preview filter` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/chroma-normalize-unit.log`, `chroma-normalize-tsc.log`.

### 경계 수정: 프리뷰 오클루전 컬링의 미상 에셋 크기·경로 방어 (2026-12-29)

- `coversPreviewStage`가 프리뷰 URL이 있는 에셋의 `width`/`height`가 NaN/Infinity이면 `NaN <= 0`과 `Math.abs(NaN - stageAspect) > 0.01`이 모두 false가 되어 "스테이지와 동일 비율의 불투명 풀프레임"으로 오인, 아래 트랙 전체를 컬링해 숨기던 경계를 수정했다. 이제 유한·양수 크기를 증명할 수 없으면 컬링하지 않으며, `path`가 없는 구버전/브라우저 에셋 레코드에서 `toLowerCase()`가 던지던 렌더 예외도 방어한다. 알려진 16:9 MP4의 정상 컬링은 그대로다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **70/70 pass**(신규 `E2: occlusion culling keeps lower layers when asset dimensions or path are unknown` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/cull-guard-unit.log`, `cull-guard-tsc.log`.

### 경계 수정: 플레이헤드 스크럽 범위를 콘텐츠 끝이 아닌 가시 레인으로 확장 (2026-12-29)

- `ClipStudio`의 `seek`가 플레이헤드를 `projectDuration(project)`로 클램프해, 빈 프로젝트에서는 플레이헤드가 0에 고정되고 마지막 클립 이후 구간(레인은 최소 12초)에는 클릭/드래그가 전부 콘텐츠 끝으로 되돌아가던 경계를 수정했다. 이제 순수 헬퍼 `clampPlayhead`가 `timelineLength`(가시 레인) 범위로 스크럽을 허용한다(비유한 입력은 0). 재생 루프와 종료 조건은 여전히 `projectDuration` 기준이라 재생은 콘텐츠 끝에서 멈춘다.
- 이 변경으로 마지막 클립 이후에 자막·스티커·마커를 배치하거나(플레이헤드를 읽는 `addTextAt`/`addStickerAt`/`handleAddMarker`), 콘텐츠 밖 마커로 시크하는 경로가 동작한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **71/71 pass**(신규 `E3: the playhead scrubs over the visible lane instead of stopping at the last clip` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/playhead-range-unit.log`, `playhead-range-tsc.log`.

### 경계 수정: 콘텐츠 끝 이후에서 시작한 전방 재생이 되감기지 않도록 (2026-12-29)

- 플레이헤드가 가시 레인까지 스크럽되므로(직전 수정) 마지막 클립 이후에 놓인 상태에서 J/K/L의 전방 재생(`L`)을 시작하면, rAF 틱의 `next >= total → next = total` 규칙이 플레이헤드를 콘텐츠 끝으로 되감아 버리던 회귀 경계를 수정했다. 순수 헬퍼 `advancePlayhead(playhead, dt, rate, contentEnd)`로 전송 스텝을 분리해, 콘텐츠 내부에서는 기존처럼 정확히 끝에서 멈추고, 콘텐츠 끝을 넘어선 위치에서는 그 자리에서 정지하며(되감기 없음), 역방향은 0에서 멈춘다. 프레임 갭은 0.1초로 제한하고 비유한 입력은 0으로 폴백한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **72/72 pass**(신규 `E3: transport stops in place when playback starts past the content end` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/transport-step-unit.log`, `transport-step-tsc.log`.

### 경계 수정: 인스펙터 길이(duration) 편집의 소스 범위·프리즈 동기화 (2026-12-29)

- 인스펙터 숫자 입력이 `updateClip({ duration })`로 클립 길이만 바꿔, 미디어/오디오 클립의 `sourceSpan`·`freeze`가 길이와 어긋나던 경계를 수정했다(예: 8초 소스 + 2초 프리즈 클립을 3초로 줄이면 `sourceSpan=8`·`freeze=2`가 그대로 남아 3초 클립이 8초 소스 범위를 들고 있었고, `setClipFreeze(clip, 0)`이 길이를 다시 8초로 튀게 했다). 아웃포인트 트림과 같은 규칙을 `syncClipSpanToDuration`으로 공유해 `updateClip`의 `duration` 패치(객체/함수 형태 모두)가 소스 내부로 줄일 때는 `sourceSpan`을 깎고 프리즈를 0으로, 소스 끝을 넘길 때는 초과분을 프리즈 홀드로 계산한다. `duration`이 없는 패치와 텍스트·스티커 클립은 그대로다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **73/73 pass**(신규 `E3: inspector duration edits keep source span and freeze consistent` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/duration-sync-unit.log`, `duration-sync-tsc.log`.

### 경계 수정: 이동 없는 클릭·트림이 no-op 되돌리기 단계와 dirty를 만들지 않도록 (2026-12-29)

- 타임라인 클립을 클릭만 해도(포인터 다운→업, 이동 0) `moveClip(clipId, clip.start)`이 호출되고, 트림 핸들을 제자리에서 놓아도 `trimClip`이 호출되어 항상 새 프로젝트 클론을 만들어 `updatedAt` 갱신·Undo 스텝 추가·dirty/자동저장을 유발하던 경계를 수정했다. 이제 `moveClip`은 같은 트랙·같은 시작 시각(클램프 후)이면 입력 프로젝트를 그대로 반환하고, `trimClip`은 요청 시각이 현재 해당 에지와 정확히 같으면 그대로 반환한다. `ClipStudio`의 `handleMoveClip`/`handleTrimClip`도 동일 객체 반환 시 `mutate`를 건너뛰어 dirty를 올리지 않는다. 실제 이동·트림·다른 트랙으로의 이동은 기존처럼 새 프로젝트를 반환한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **74/74 pass**(신규 `E3: a click without dragging leaves no undo step or dirty mutation` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/noop-drag-unit.log`, `noop-drag-tsc.log`.

### 경계 수정: 잠긴 트랙의 인스펙터 트랙 선택기 유지 (2026-12-29)

- 현재 클립이 잠긴 트랙에 있을 때 인스펙터의 트랙 선택기가 잠긴 후보를 필터링해 `<select value={track.id}>`가 일치하는 `<option>` 없이 비어 보이던 경계를 수정했다. 순수 헬퍼 `trackMoveOptions`가 현재 트랙을 항상 유지하고, 다른 잠긴 트랙과 호환되지 않는 종류는 제외한다.
- 선택기는 잠긴 트랙에서 `disabled`로 읽기 전용 표시되며, `moveClip`의 잠긴 소스 트랙 거부도 유지된다. 단위 검증: `studio-contract.test.ts` **75/75 pass**(신규 `E3: inspector track selector keeps a locked current track instead of going blank` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/locked-track-picker-unit.log`, `locked-track-picker-tsc.log`.

### 경계 수정: 가로 클립 가상화 창의 비유한 레이아웃 입력 방어 (2026-12-29)

- 타임라인 스크롤러가 분리되거나 0크기로 측정되는 순간 `viewport.left`/`width`가 NaN·Infinity가 될 수 있고, `virtualClipWindow`가 그 값으로 필터링하면 모든 클립이 탈락해 타임라인이 빈 레인처럼 보이던 경계를 수정했다. 이제 뷰 경계가 비유한 값이면 컬링하지 않고 보수적으로 전체 클립을 유지하며, 비유한/음수 오버스캔은 0으로 처리하고 역순 경계도 같은 구간으로 본다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **76/76 pass**(신규 `E2: horizontal clip culling keeps clips when layout bounds are non-finite` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/clip-window-guard-unit.log`, `clip-window-guard-tsc.log`.

### 경계 수정: 저장·임포트된 텍스트·스티커 메타데이터 정규화 (2026-12-29)

- 저장 프로젝트 JSON의 텍스트 클립에서 `text` 블록이 없거나 `content`가 null·비문자열이면 프리뷰의 `wrapCaptionText()`와 타임라인 `.slice()`가 예외를 던지고, `color`가 null이면 인스펙터 `baseHex()`가 크래시하던 경계를 수정했다. `normalizeProject`가 텍스트의 content/fontSize/color/background/bold/align과 스티커의 glyph/size/color/background를 각각 안전한 기본값과 허용 범위로 정규화한다(3·4자리 hex 확장 및 6·8자리 alpha hex 지원, 잘못된 색상은 기본값).
- 정상 메타데이터는 그대로 보존되고 정규화는 멱등적이다. 단위 검증: `studio-contract.test.ts` **77/77 pass**(신규 `E1: persisted text and sticker metadata are normalized before preview` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/graphic-normalize-unit.log`, `graphic-normalize-tsc.log`.

### 경계 수정: `.fmproj` 저장·복구의 손상·부분저장·버전 호환 방어 (2026-12-29)

- 프로젝트 저장/복구 JSON을 검증 없이 `normalizeProject`로 넘기던 경계를 수정했다. 새 순수 코덱 `projectFile.ts`가 `.fmproj` 봉투(`format`/`version`/`project`)와 이전 bare JSON을 모두 디코드하고, 잘린 JSON·`project` 누락 봉투·필수 `tracks`/`id` 누락을 `malformed-json`/`partial`로 거부한다. v0(또는 버전 누락) 프로젝트는 v1로 마이그레이션하며, 더 새 빌드의 파일(`version > 1`)은 `future-version`으로 거부해 조용한 다운그레이드/덮어쓰기를 막는다.
- `normalizeProject`도 v0를 v1로 올리고 비배열 `tracks`/`markers`를 복구한다. `ClipStudio`의 복구 프로브·프로젝트 열기·저장 경로가 코덱을 사용하고, `MockCore`는 프로젝트/복구 슬롯을 `.fmproj` 봉투로 저장하되 기존 bare 객체를 계속 읽는다. 손상된 프로젝트 맵 JSON이나 저장 quota 실패를 성공으로 삼키지 않고 거부해 복구 초안을 지우지 않는다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **78/78 pass**(신규 `E1: .fmproj codec rejects corrupt/partial/future files and migrates legacy v0` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/fmproj-compat-unit.log`, `fmproj-compat-tsc.log`.

### 경계 수정: 자동저장 복구의 `.fmproj` 로컬 드래프트 폴백과 스냅샷 시각 (2026-12-29)

- 자동저장이 `pinion.studio.draft.<id>`에 원본 JSON을 쓰고도 복구 프로브는 core recovery 슬롯만 읽어, core 슬롯이 없거나 손상되면 로컬 드래프트가 복구되지 않던 경계를 수정했다. 이제 드래프트도 `.fmproj` 봉투로 저장하고, `pickRecoveryCandidate`가 core와 로컬 드래프트 중 7일 이내·클립 보유·유효 버전의 최신 스냅샷을 선택한다(손상/빈/미래 버전 후보는 무시).
- 자동저장·언마운트 스냅샷은 저장 시각으로 `updatedAt`을 찍어 Rust `save_recovery_in`과 동일하게 7일 복구 창이 마지막 수동 저장이 아니라 자동저장 시각을 기준으로 삼는다. MockCore 복구 저장도 같은 스냅샷을 사용하며, 복구 적용 시 해당 드래프트 키를 삭제한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **79/79 pass**(신규 `E1: recovery picks the newest valid .fmproj draft when core recovery is absent or corrupt` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/recovery-draft-unit.log`, `recovery-draft-tsc.log`.

### 경계 수정: 프로젝트 전환·새 프로젝트 시 미저장 작업 복구 스냅샷 보존 (2026-12-29)

- 편집 중인 프로젝트가 dirty인 상태에서 프로젝트 목록에서 다른 프로젝트를 열거나 새 프로젝트를 만들면 기존 변경이 저장·복구 스냅샷 없이 사라지던 경계를 수정했다. `newBlankProject`는 core 복구 슬롯만 저장하고 로컬 `.fmproj` 드래프트를 남기지 않았고, `loadProject`는 dirty 여부를 확인하지 않았다.
- 이제 두 경로 모두 `preserveDirtyProject()`로 현재 프로젝트를 `.fmproj` 드래프트와 core 복구 슬롯에 먼저 스냅샷한 뒤 `replaceProject`를 수행한다. 기존 `writeRecoveryDraft`를 공유해 저장 시각(`updatedAt`)과 손상/버전 검증 규칙이 자동저장·언마운트 경로와 동일하다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **80/80 pass**(신규 `E1: switching or creating a project preserves a dirty recovery snapshot first` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/project-switch-recovery-unit.log`, `project-switch-recovery-tsc.log`.

### 경계 수정: 저장 프로젝트의 손상된 자산 메타데이터 정규화와 임시 프리뷰 URL 제거 (2026-12-29)

- 저장된 프로젝트의 `assets[]`에 `name:null`, 잘못된 `kind`, 비유한 `durationSec`/`width`/`height`/`fps`, 음수 `sizeBytes`가 들어오면 `normalizeProject`가 이를 방치해 미디어 빈·타임라인 추가 시 `asset.name.replace()`와 크기/길이 계산이 오염되던 경계를 수정했다. 이제 자산 `id`/`name`/`kind`/`path`/`sourceClipId`/`durationSec`/`width`/`height`/`fps`/`hasAudio`/`sizeBytes`/`channels`/`missing`을 유한·허용 범위로 정규화하고 유효한 값은 그대로 보존한다.
- `StudioAsset.url`은 현재 세션의 blob/asset 프리뷰 핸들이므로 라이브 정규화에서는 유지하되, `.fmproj` 인코딩·디코딩 시 제거해 재시작 후 죽은 blob URL을 재사용하지 않고 코어에서 다시 해석하게 했다. 자산 정규화는 멱등적이다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **81/81 pass**(신규 `E1: persisted asset metadata is normalized and transient preview URLs are dropped` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/asset-normalize-unit.log`, `asset-normalize-tsc.log`.

### 경계 수정: `.fmproj` 봉투 무결성 체크섬과 이전 봉투 호환 (2026-12-29)

- `.fmproj` 봉투에 정규화된 프로젝트 페이로드의 FNV-1a 32-bit 체크섬(`fnv1a32:xxxxxxxx`)을 기록하고, 디코드 시 키 순서에 무관한 canonical JSON으로 재계산해 값 변조·부분 손상이면 `checksum-mismatch`로 거부하도록 했다. 잘린 JSON은 기존 `malformed-json`, 필수 필드 누락은 `partial`로 계속 구분한다.
- 체크섬이 없는 직전 v1 봉투와 legacy bare JSON은 계속 읽고 v0→v1 마이그레이션도 유지한다. 키 순서만 다른 봉투는 canonical 정렬 덕분에 정상 통과하며, 더 새 버전은 체크섬 검증보다 먼저 `future-version`으로 거부한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **81/81 pass**(기존 `.fmproj codec` 계약 테스트에 체크섬 변조·무체크섬 호환·키 재정렬 단언 추가), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/fmproj-checksum-unit.log`, `fmproj-checksum-tsc.log`.

### 경계 수정: 자동저장 복구 저장·삭제의 순차 직렬화 (2026-12-29)

- 자동저장 디바운스·언마운트 플러시·프로젝트 전환·수동 저장이 겹치면 `studio_recovery_save` IPC가 비동기로 완료되는 순서에 따라 오래된 스냅샷이 최신 스냅샷을 덮거나, 수동 저장이 지운 복구 슬롯을 뒤늦게 되살릴 수 있던 경계를 수정했다. `recoveryQueue.ts`의 `createRecoveryQueue`가 save/clear를 FIFO 체인으로 직렬화하고 이전 작업 실패 후에도 다음 작업을 계속 실행한다.
- `ClipStudio`의 자동저장·언마운트·전환 보존·수동 저장 후 clear·복구 적용/폐기 clear가 모두 같은 큐 어댑터를 사용하며, 직접 core 복구 호출은 어댑터 1곳씩만 남겼다. 수동 저장은 진행 중인 자동저장 완료를 기다린 뒤 clear하므로 저장 직후 stale recovery가 부활하지 않는다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **82/82 pass**(신규 `E1: recovery writes are serialized so an older autosave cannot overwrite a clear` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/recovery-queue-unit.log`, `recovery-queue-tsc.log`.

### 경계 수정: 네이티브 `.fmproj` 봉투 저장·복구와 legacy `.json` 호환 (2026-12-29)

- Rust 코어(`studio.rs`)가 프로젝트와 복구 슬롯을 bare `<id>.json`으로만 읽고 써서, TS 코덱이 거부하는 잘린 JSON·부분 프로젝트·체크섬 변조·미래 버전 파일도 네이티브 경로에서 그대로 로드되던 경계를 수정했다. 이제 네이티브도 `{format:"fullmoon-studio-project", version:1, checksum, project}` `.fmproj` 봉투로 저장하고, 디코드 시 `empty`/`malformed-json`/`unsupported-format`/`partial`/`future-version`/`checksum-mismatch`를 구분해 거부한다.
- 저장은 `<id>.fmproj`, 복구는 `recovery.fmproj`로 쓰고 성공 후 legacy `<id>.json`/`recovery.json`은 best-effort로 정리한다. 목록·로드는 `.fmproj`를 우선하며 legacy `.json`은 쌍이 없을 때만 읽고, 손상된 `.fmproj`가 있으면 오래된 legacy 사본을 되살리지 않는다. 삭제와 `studio_recovery_clear`는 두 경로를 모두 지운다. 체크섬은 canonical JSON(키 정렬·정수 float 정규화) + UTF-16 코드 유닛 FNV-1a 32-bit로 TS `projectFile.ts` 코덱과 같은 값을 낸다.
- 검증: `studio-contract.test.ts` **83/83 pass**(신규 `E1: native .fmproj persistence mirrors the TS envelope and keeps legacy JSON readable` 포함), `tsc --noEmit` 통과, Rust 코덱은 `rustfmt --emit stdout` 파싱 통과 + TS/emulated-Rust 체크섬 패리티 일치(대형 cargo 빌드 생략). 로그: `/mnt/ssd120/evidence/fullmoon-studio/native-fmproj-unit.log`, `native-fmproj-tsc.log`, `native-fmproj-checksum-parity.log`.

### 경계 수정: 복구 수락 시 문서를 dirty로 유지해 자동저장 재가동 (2026-12-29)

- 복구 다이얼로그에서 스냅샷을 수락하면 `replaceProject(normalizeProject(recovery.project), false)`로 dirty를 내리고 core 복구 슬롯과 로컬 `.fmproj` 드래프트를 바로 지워, 복원된 작업이 프로젝트 저장소에 커밋되지 않은 상태로 앱을 닫으면 조용히 유실되던 경계를 수정했다. 이제 수락 시 `dirty=true`로 두어 1.2초 자동저장과 언마운트 플러시가 같은 직렬화 큐로 드래프트·복구 슬롯을 다시 채운다.
- 복구 스냅샷은 수동 저장이나 프로젝트 전환 없이도 다음 실행에서 다시 제안되며, 사용자가 명시적으로 저장하면 그때 복구 슬롯과 드래프트가 정리된다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **84/84 pass**(신규 `E1: restored recovery stays dirty so autosave re-arms the recovery slots` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/recovery-restore-dirty-unit.log`, `recovery-restore-dirty-tsc.log`.

### 경계 수정: 창 종료 시 자동저장 디바운스 중 편집분 플러시 (2026-12-29)

- 자동저장은 1.2초 디바운스 뒤에 로컬 `.fmproj` 드래프트와 core 복구 슬롯을 쓰고, 언마운트 정리는 React 트리 해제 때만 실행되므로 웹뷰 문서가 곧바로 파괴되는 창 종료·새로고침에서는 디바운스 안에 있던 마지막 편집이 유실되던 경계를 수정했다.
- `pagehide`/`beforeunload` 핸들러가 dirty일 때 `writeRecoveryDraft`로 로컬 드래프트를 동기 기록하고 같은 직렬화 큐로 core 복구 슬롯 저장을 큐잉하며, 등록 해제도 짝으로 처리한다. 큐잉 덕분에 직전 clear/저장 순서를 뒤집지 않고, 다음 실행의 복구 프로브가 이 드래프트를 그대로 제안한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **85/85 pass**(신규 `E1: window close flushes a dirty snapshot before the autosave debounce fires` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/window-close-flush-unit.log`, `window-close-flush-tsc.log`.

### 경계 수정: 자동저장 시각 표시가 다른 프로젝트·이후 편집으로 새지 않도록 (2026-12-29)

- 헤더의 자동저장 표시(`autosaveAt`)는 한 번 설정되면 지워지지 않아, 프로젝트를 전환하거나 새 프로젝트를 연 뒤 첫 편집에서 이전 프로젝트의 "자동저장됨 · HH:MM"이 그대로 보이고, 수동 저장 뒤 새로 편집해도 이전 자동저장 시각이 남아 실제로 저장되지 않은 변경을 저장된 것처럼 표시하던 경계를 수정했다.
- 이제 편집(`mutate`)과 프로젝트 교체(`replaceProject`)에서 `autosaveAt`을 초기화하고, 직렬화 큐에 남아 있던 이전 프로젝트의 저장이 늦게 완료돼도 현재 프로젝트 id와 일치할 때만 시각을 갱신한다. `dirty` 기반의 saved/unsaved/autosaved 구분은 그대로 유지된다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **86/86 pass**(신규 `E1: autosave timestamp never leaks across projects or newer edits` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/autosave-timestamp-unit.log`, `autosave-timestamp-tsc.log`.

### 경계 수정: 프로젝트 삭제 시 자동저장 드래프트·복구 슬롯 정리 (2026-12-29)

- 프로젝트 목록에서 프로젝트를 삭제해도 `pinion.studio.draft.<id>` 로컬 `.fmproj` 드래프트와 해당 프로젝트의 core 복구 슬롯이 남아, 다음 실행의 복구 프로브가 삭제한 프로젝트를 그대로 다시 제안하던 경계를 수정했다.
- `ProjectDialog` 삭제 성공 콜백이 상위 `forgetDeletedProject`를 호출해 로컬 드래프트를 지우고, `studio_recovery_load()` 결과의 id가 삭제 대상과 일치할 때만 직렬화된 `recoveryQueue.clear()`로 복구 슬롯을 비운다(직접 `studio_recovery_clear` 호출 없음). 다른 프로젝트의 복구 슬롯은 건드리지 않는다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **87/87 pass**(신규 `E1: deleting a project forgets its local draft and matching recovery slot` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/delete-draft-purge-unit.log`, `delete-draft-purge-tsc.log`.

### 경계 수정: 복구 프로브가 죽은 `.fmproj` 드래프트를 정리해 저장소 할당량 누수 방지 (2026-12-29)

- 로컬 `pinion.studio.draft.*` 드래프트는 복구 프로브가 손상·빈 프로젝트·7일 초과 사유로 무시하기만 하고 삭제하지 않아, 프로젝트를 전환·삭제할 때마다 쌓여 localStorage 할당량을 소비하던 경계를 수정했다. 할당량이 차면 이후 자동저장 드래프트 쓰기가 조용히 실패한다.
- `projectFile.ts`에 `isRecoverableSnapshot`을 공유 술어로 추출하고 `pruneDeadDrafts(entries, nowMs, maxAgeMs)`를 추가해 복구 불가능한 키(`deadKeys`)와 계속 제안 가능한 `live`를 분리한다. 복구 프로브는 `pickRecoveryCandidate` 전에 dead 키만 삭제하므로 7일 이내의 다른 유효 드래프트나 코어 슬롯은 건드리지 않는다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **88/88 pass**(신규 `E1: recovery probe prunes dead .fmproj drafts but keeps offerable ones` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/prune-dead-drafts-unit.log`, `prune-dead-drafts-tsc.log`.

### 경계 수정: 저장된 프로젝트보다 오래된 복구 스냅샷 제안 차단 (2026-12-29)

- 수동 저장이 프로젝트 파일 쓰기를 마친 직후 복구 슬롯 정리·로컬 드래프트 삭제가 끊기면(앱 종료·IPC 오류), 다음 실행의 복구 프로브가 방금 저장한 것보다 오래된 스냅샷을 제안해 복원 시 더 새로운 저장본을 조용히 되돌릴 수 있던 경계를 수정했다.
- `pickRecoveryCandidate`가 선택적 `savedStamps`(id → 저장본 `updatedAt`)를 받아, 저장본 시각이 스냅샷과 같거나 더 새로우면 후보에서 제외하도록 했다. ClipStudio 프로브는 후보가 있을 때만 `studio_project_list()`로 저장본 시각을 조회해 전달하고, 조회 실패 시 기존 후보로 안전하게 폴백한다. 탈락한 상위 후보 때문에 다른 프로젝트의 유효 드래프트가 가려지지 않는다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **89/89 pass**(신규 `E1: recovery never offers a snapshot older than the saved project` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/recovery-saved-stamp-unit.log`, `recovery-saved-stamp-tsc.log`.

### 경계 수정: 모달 다이얼로그가 열려 있으면 편집 단축키 차단 (2026-12-29)

- 복구·프로젝트·내보내기 모달이 떠 있어도 전역 키 핸들러가 계속 동작해, 복구 다이얼로그 앞에서 `Cmd/Ctrl+S`를 누르면 자리표시자 프로젝트가 저장되면서 `recoveryQueue.clear()`가 결정 중이던 복구 슬롯을 지워버리던 경계를 수정했다. `Space`/`J`/`K`/`L`/`S`/`Delete`/`Cmd+Z`도 모달 뒤 문서를 바꿀 수 있었다.
- 이제 전역 단축키 핸들러가 `recovery || projectsOpen || exportOpen`일 때 즉시 반환해 모달이 키보드를 소유한다. 복구 수락/폐기, 프로젝트 열기/삭제, 저장 버튼은 기존 경로 그대로 동작한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **90/90 pass**(신규 `E1: modal dialogs block editing shortcuts so Cmd+S cannot clear a pending recovery` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/modal-shortcut-gate-unit.log`, `modal-shortcut-gate-tsc.log`.

### 경계 수정: 저장본보다 오래된 슈퍼시드 드래프트도 프로브에서 정리 (2026-12-29)

- 직전 수정으로 저장본보다 오래된 스냅샷은 제안하지 않게 됐지만, 그런 `.fmproj` 드래프트는 7일 동안 저장소에 남아 매 실행마다 `studio_project_list()` 조회를 유발하고 할당량을 차지하던 경계를 수정했다.
- `isSupersededBySaved`를 공유 술어로 분리해 `pickRecoveryCandidate`와 `pruneDeadDrafts(entries, nowMs, maxAgeMs, savedStamps)`가 같은 기준을 쓰도록 했다. 프로브는 저장본 시각을 얻은 뒤 슈퍼시드된 드래프트 키만 추가로 삭제하고, 그 뒤 후보를 다시 고른다. 저장본보다 새로운 드래프트와 다른 프로젝트의 유효 드래프트는 유지된다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **91/91 pass**(신규 `E1: superseded drafts are pruned once the saved project is newer` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/prune-superseded-drafts-unit.log`, `prune-superseded-drafts-tsc.log`.

### 경계 수정: 복구 폐기가 제안된 스냅샷만 버리도록 범위 축소 (2026-12-29)

- 복구 다이얼로그의 "폐기"가 core 복구 슬롯을 무조건 지우고 `pinion.studio.draft.*` 키를 전부 삭제해, 제안된 후보와 다른 프로젝트의 유효한 드래프트·복구 슬롯까지 함께 사라지던 경계를 수정했다. 또한 `Object.keys(localStorage)`가 저장소 접근 거부 환경에서 예외를 던지던 경로도 제거했다.
- 이제 폐기는 제안된 후보의 `draftKey`와 같은 프로젝트 id의 드래프트만 제거하고, `studio_recovery_load()`로 확인한 core 슬롯이 그 프로젝트일 때만 직렬화 큐의 `recoveryQueue.clear()`를 호출한다. 다른 프로젝트의 복구는 그대로 남아 다음 실행에서 제안된다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **92/92 pass**(신규 `E1: discarding a recovery leaves other projects' drafts and core slots intact` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/discard-scoped-recovery-unit.log`, `discard-scoped-recovery-tsc.log`.

### 경계 수정: 복구 폐기 후 남은 후보를 같은 세션에서 다시 제안 (2026-12-29)

- 직전 수정으로 폐기가 제안된 스냅샷만 지우게 되면서, 다른 프로젝트의 유효한 복구(코어 슬롯 또는 드래프트)가 남아 있어도 다이얼로그가 닫힌 채 다음 실행까지 제안되지 않던 경계를 수정했다.
- 이제 폐기는 제거 후 `studio_recovery_load()`로 남은 코어 슬롯을 확인하고(그 프로젝트면 직렬화 큐로 clear), `pruneDeadDrafts(readStudioDraftEntries())` 결과와 함께 `pickRecoveryCandidate`를 다시 실행해 남은 후보가 있으면 즉시 `setRecovery`로 제안한다. 거절한 스냅샷은 드래프트 키·매칭 코어 슬롯이 모두 제거되므로 같은 후보가 반복 제안되지 않는다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **92/92 pass**(기존 `E1: discarding a recovery leaves other projects' drafts and core slots intact`에 재제안 단언 추가), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/discard-next-candidate-unit.log`, `discard-next-candidate-tsc.log`.

### 경계 수정: 저장 IPC 진행 중 편집이 저장 완료 처리로 덮이지 않도록 (2026-12-29)

- `saveProject`가 `await core.studio_project_save(saved)` 동안 사용자가 계속 편집하면, 저장 완료 후 `setHistory(present: saved)`로 더 새로운 편집을 덮어쓰고 `recoveryQueue.clear()`·드래프트 삭제로 복구 슬롯까지 비운 뒤 `setDirty(false)`를 걸어, 저장 완료 직전의 편집이 유실될 수 있던 경계를 수정했다.
- `revisionRef`를 도입해 `mutate`·`replaceProject`·`undo`·`redo`가 문서 변경 시 동기적으로 증가시키고, `saveProject`는 저장 시작 시점의 revision과 완료 시점을 비교해 같을 때만 history present 교체·복구 정리·`setDirty(false)`를 수행한다. 저장 중 편집이 끼면 더 새로운 문서와 dirty, 복구 슬롯을 그대로 유지해 다음 자동저장·저장이 이어받는다. `undo`/`redo`도 자동저장 시각을 초기화한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **93/93 pass**(신규 `E1: an in-flight save never clears dirty or recovery for newer edits` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/save-revision-guard-unit.log`, `save-revision-guard-tsc.log`.

### 경계 수정: 네이티브 프로젝트 목록의 타임스탬프 정렬을 파싱 값 기준으로 (2026-12-29)

- Rust `now_iso()`는 `Rfc3339` 포맷으로 소수점 이하 0을 생략하므로(`...00.5Z`), `list_projects_in`의 문자열 비교는 `...00.5Z`를 `...00.55Z`보다 뒤(최신)로 잘못 정렬하던 경계를 수정했다. 프로젝트 목록 최신순이 틀어지면 프로젝트 다이얼로그 순서와 최신 프로젝트 판단이 어긋난다.
- `timestamp_millis()`(파싱된 UTC 밀리초, 실패 시 0)를 추가하고 `items.sort_by(|a, b| timestamp_millis(&b.updated_at).cmp(&timestamp_millis(&a.updated_at)))`로 정렬한다. Rust 단위 테스트 `project_list_orders_by_parsed_timestamp_not_raw_text`를 추가했다.
- 검증: `studio-contract.test.ts` **94/94 pass**(신규 `E1: native project list orders by parsed timestamp, not raw Rfc3339 text` 포함), `tsc --noEmit` 통과, `rustfmt --emit stdout` 파싱 통과(대형 cargo 빌드 생략). 로그: `/mnt/ssd120/evidence/fullmoon-studio/rust-timestamp-sort-unit.log`, `rust-timestamp-sort-tsc.log`.

### 경계 수정: 네이티브 저장이 미래 버전 프로젝트를 v1 봉투로 쓰지 못하도록 (2026-12-29)

- Rust `normalize_project`는 `version == 0`만 v1로 올리고 더 큰 버전은 그대로 두므로, 미래 빌드의 프로젝트(`version > 1`)를 `save_project_in`/`save_recovery_in`에 넘기면 봉투 `version: 1` 안에 `project.version: 5`가 들어간 파일이 만들어지고, 그 직후 디코더가 `future-version`으로 거부해 방금 저장한 파일을 스스로 읽지 못하는 경계가 있었다.
- `ensure_supported_project_version()`을 추가해 프로젝트·복구 저장 모두 정규화 전에 `version > PROJECT_FILE_VERSION`을 `Error::Invalid`로 거부한다(v0 마이그레이션과 v1은 계속 허용). TypeScript `encodeProjectFile`이 이미 하는 거부와 네이티브 경로가 같아졌다.
- 검증: `studio-contract.test.ts` **95/95 pass**(신규 `E1: native save rejects future-version projects before writing a v1 envelope` 포함), `tsc --noEmit` 통과, `rustfmt --emit stdout` 파싱 통과(대형 cargo 빌드 생략). 로그: `/mnt/ssd120/evidence/fullmoon-studio/rust-future-save-unit.log`, `rust-future-save-tsc.log`.

### 경계 수정: `?studio=stress` 벤치마크 픽스처가 복구 드래프트를 남기지 않도록 (2026-12-29)

- 벤치마크 픽스처(`?studio=stress`, 64트랙×4클립)는 복구 프로브만 건너뛰고 자동저장·언마운트 플러시·`pagehide` 플러시·프로젝트 전환 보존은 그대로 실행해, 로컬 `.fmproj` 드래프트와 core 복구 슬롯에 256클립 픽스처를 남기던 경계를 수정했다. 이후 일반 실행에서 이 픽스처가 복구 후보로 제안된다.
- `isStressStudioFixture()` 헬퍼로 스트레스 감지를 한 곳에 모으고, 네 복구 쓰기 경로가 모두 즉시 반환하도록 했다. 수동 저장처럼 명시적 동작은 그대로 둔다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **96/96 pass**(신규 `E1: the ?studio=stress fixture never writes autosave drafts or recovery slots` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/stress-fixture-recovery-unit.log`, `stress-fixture-recovery-tsc.log`.

### 경계 수정: MockCore 프로젝트 목록도 파싱 시각으로 정렬 (2026-12-29)

- Rust 목록은 파싱 시각 정렬로 고쳤지만 브라우저 `MockCore.studio_project_list()`는 여전히 `updatedAt.localeCompare` 문자열 비교를 써서, 오프셋이 다른 타임스탬프(`+09:00`)나 소수 자릿수가 다른 값이 섞인 프로젝트 목록 순서가 어긋나던 경계를 수정했다.
- `Date.parse`가 유효하면 밀리초 차이로 내림차순 정렬하고, 파싱 불가 문자열만 기존 문자열 비교로 폴백한다. 이제 네이티브와 브라우저 코어가 같은 순서 규칙을 쓴다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **97/97 pass**(신규 `E1: mock project list also orders by parsed timestamps` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/mock-timestamp-sort-unit.log`, `mock-timestamp-sort-tsc.log`.

### 경계 수정: 프로젝트 저장 실패 토스트가 미디어 가져오기 오류를 재사용하던 문제 (2026-12-29)

- `saveProject`의 실패 경로가 `studio.importError`("미디어를 가져오지 못했어요…")를 띄워, 저장 실패(용량·권한·손상 프로젝트)를 사용자가 미디어 가져오기 실패로 오인하던 i18n/UX 경계를 수정했다.
- `studio.saveError` 키를 ko/en 사전에 추가하고 저장 실패 catch에서만 사용한다. 미디어 가져오기 경로는 계속 `studio.importError`를 쓴다. 저장 실패 시에는 기존대로 `setDirty`/`recoveryQueue.clear()`를 호출하지 않아 dirty와 복구 슬롯을 보존한다.
- 단위 검증: `node --experimental-strip-types --test scripts/studio-contract.test.ts` **98/98 pass**(신규 `E1: a failed project save reports a save error, not a media import error` 포함), `tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/save-error-toast-unit.log`, `save-error-toast-tsc.log`.

### 경계 수정: 키프레임·속도·크로마키·더킹 편집의 Undo/Redo 경계 (2026-12-29)

- 키프레임·속도·크로마키·오디오 더킹 편집은 모두 `updateClip`/`updateKeyframe`/`removeKeyframe`/`changeClipSpeed`/`setClipFreeze` → `mutate` 경로를 타는데, 값이 그대로인 편집(활성 속도 프리셋 재클릭, 현재 크로마·더킹 값 재전송, 같은 키프레임 값 재입력, 없는 키프레임 id 삭제)도 새 스냅샷을 commit해 **죽은 Undo 단계**가 쌓이고 Redo 스택을 지우던 경계를 수정했다. 이제 이 함수들은 정규화 결과가 `updatedAt`만 다른 동일 문서면 원본 프로젝트를 그대로 반환한다(`documentUnchanged`).
- `changeClipSpeed`는 `sourceTime / newSpeed`로 **이전 속도와 새 속도를 두 번 나눠** 2×→4×에서 길이가 두 번 줄고 4×→1×에서 복원되지 않던 결함이 있었다(1×에서만 우연히 맞음). `sourceSpan / speed + freeze`(=`setClipFreeze`·`syncClipSpanToDuration`과 같은 base)로 고쳐 같은 소스 구간을 유지하고, 같은 속도 재선택은 조기 반환한다.
- `mutate`는 모델이 같은 프로젝트 객체를 돌려준 거부/무변경 편집(잠긴 트랙·비유한 값)에서 revision·dirty·autosaveAt을 건드리지 않는다(히스토리에 없어 Undo로 되돌릴 수 없는 "저장되지 않은 변경"이 생기던 경계). `undo`/`redo`는 스택 끝에서 조기 반환해 깨끗한 프로젝트를 dirty로 뒤집고 자동저장을 재가동하지 않는다(`historyRef`).
- 단위 검증: `PATH=/opt/node22/bin:$PATH npm test` **155/155 pass**(신규 `E1: no-op keyframe/speed/chroma/ducking edits leave no undo step or dirty flag` 포함, `studio-contract.test.ts` 99/99), `npx tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/undo-boundary-npm-test.log`, `undo-boundary-tsc.log`.

### 경계 수정: 복구 폐기 후 재제안에도 저장본 스탬프 게이트 적용 (2026-12-29)

- 복구 다이얼로그에서 한 후보를 폐기한 뒤 다음 후보를 즉시 다시 제안하는 경로(`discardRecovery`)가 마운트 프로브와 달리 `studio_project_list()`의 저장 시각 스탬프를 조회하지 않고 `pickRecoveryCandidate(slot, live)`를 그대로 호출했다. 그래서 다른 프로젝트에 남은 드래프트가 이미 저장된 리비전보다 오래되어도(저장은 끝났고 복구 슬롯 정리만 끊긴 경우) 재제안되어, 복구하면 프로젝트가 저장본보다 뒤로 롤백될 수 있던 경계를 수정했다.
- 이제 폐기 후 재제안도 프로브와 같은 게이트를 탄다: 후보가 있을 때만 프로젝트 목록을 읽어 `stamps`를 만들고, `pruneDeadDrafts(live, Date.now(), RECOVERY_MAX_AGE_MS, stamps)`로 대체된 드래프트를 제거한 뒤 `pickRecoveryCandidate(slot, freshDrafts, Date.now(), RECOVERY_MAX_AGE_MS, stamps)`로 고른다. 목록 조회가 실패하면 기존 후보를 그대로 제안한다.
- 단위 검증: `PATH=/opt/node22/bin:$PATH npm test` **155/155 pass**(기존 `E1: discarding a recovery leaves other projects' drafts and core slots intact`에 재제안 스탬프 게이트 단언·대체 드래프트 제외 동작 단언 추가, `studio-contract.test.ts` 99/99), `npx tsc --noEmit` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/discard-reoffer-stamps-npm-test.log`, `discard-reoffer-stamps-tsc.log`.

### 경계 수정: 프로젝트 삭제가 확인 없이 즉시 실행되던 문제 (2026-12-29)

- **원인**: 프로젝트 목록 카드의 휴지통 버튼이 한 번 클릭되면 `studio_project_delete(item.id)`를 바로 호출했고, `studio.deleteConfirm` 문구는 다이얼로그 하단의 고정 각주로만 쓰였다. 삭제 성공 뒤 `onDeleted`가 로컬 드래프트와 같은 프로젝트의 복구 슬롯까지 정리하므로, 잘못 클릭 한 번으로 저장 프로젝트와 복구본이 함께 영구 소실될 수 있던 UX 경계다.
- **수정(fix-first)**: 카드마다 `pendingDeleteId` 확인 상태를 추가해 첫 휴지통 클릭은 파괴적 IPC를 호출하지 않고 카드 안에 인라인 확인 바(`studio.deleteConfirm`, `취소`/`삭제`)만 펼친다. `취소`는 포커스를 받은 안전한 기본 동작이며 확인 상태만 해제하고, `삭제` 버튼(`btn-danger`)을 명시적으로 눌렀을 때만 `studio_project_delete`를 실행해 기존 `onDeleted` 드래프트·복구 정리와 목록 새로고침을 이어간다. 다이얼로그를 다시 열면 확인 상태를 초기화하고, 삭제 요청 중에는 다른 열기/삭제 버튼을 비활성화한다.
- **수정 전 재현(소스 경로)**: `ProjectDialog`의 `studio_project_delete(item.id)` 호출이 휴지통 `onClick`에 직접 붙어 있었고, 확인 상태·취소 경로·확인 바가 없었다. `deleteConfirm`은 하단 각주 1곳에서만 렌더됐다.
- **수정 후 실측(browser, production preview `http://127.0.0.1:5932`, 1600×1000)**: 빈 프로젝트를 저장해 카드 1개·저장 프로젝트 1개를 만든 뒤 휴지통 클릭 → 카드 **1**·저장 **1** 유지, 확인 바 문구 표시, 취소 버튼 포커스 **true**, 삭제 버튼 `btn-danger`, 오류 **0**. 취소 클릭 → 카드 **1**·저장 **1**, 확인 바 사라지고 휴지통 복귀. 다시 휴지통→삭제 클릭 → 카드 **0**·저장 **0**, 다이얼로그 유지, 오류 **0**(`project-delete-confirm-summary.json`, `project-delete-confirm-evidence.log`).
- **회귀 방지**: 계약 테스트 `E1: project deletion requires an explicit confirmation`을 추가해 삭제 IPC가 확인 버튼 1곳에만 존재하고, 첫 휴지통 클릭은 `pendingDeleteId`만 설정하며, 취소는 IPC를 호출하지 않고, 다이얼로그 재오픈 시 확인 상태가 초기화되는 것을 단언했다. 기존 `E1: deleting a project forgets its local draft and matching recovery slot`도 그대로 통과한다.
- **검증**: `PATH=/opt/node22/bin:$PATH npm test` **156/156 pass**(`studio-contract.test.ts` 100/100), `npx tsc --noEmit` 통과, `npm run build` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/project-delete-confirm-npm-test.log`, `project-delete-confirm-tsc.log`, `project-delete-confirm-build.log`.
- **한계(정직)**: 브라우저 실측은 MockCore/localStorage 경로다. Tauri 네이티브 IPC 경로는 같은 React 핸들러를 타지만 별도 OS 다이얼로그 실측은 하지 않았다. 이 항목은 확인 게이트와 삭제 취소/확정 흐름만 다루며, 현재 열린 프로젝트를 삭제한 뒤 편집기를 빈 프로젝트로 전환할지 여부는 범위 밖이다.

### 경계 수정: 현재 열려 있는 프로젝트를 삭제하면 편집기를 새 빈 프로젝트로 전환하고 삭제 ID 부활 방지 (2026-12-30)

- **원인**: `ProjectDialog`에서 현재 열려 있는 프로젝트를 삭제하면 `forgetDeletedProject`가 로컬 드래프트와 같은 ID의 복구 슬롯만 지웠고 편집기 상태는 그대로 두었다. 그래서 편집기는 삭제된 `project.id`와 `dirty=true`를 유지했고, 1.2초 자동저장 디바운스가 도착하면 삭제된 ID의 `pinion.studio.draft.<id>`와 core 복구 슬롯을 다시 써서 다음 실행의 복구 프로브가 삭제한 프로젝트를 되살렸다. 삭제 뒤 `저장`을 누르면 `studio_project_save`가 삭제된 ID로 upsert해 저장소에 같은 프로젝트 파일을 재생성했다(TS/Rust 모두 파일명이 `id` 기반).
- **수정**:
  - `deletedProjectIdsRef`로 삭제된 프로젝트 ID를 기억하고, 자동저장 디바운스·언마운트 정리·`pagehide`/`beforeunload` 플러시·프로젝트 전환 `preserveDirtyProject`가 삭제된 ID 스냅샷을 쓰지 않도록 막았다.
  - `forgetDeletedProject`가 현재 열려 있는 ID를 삭제한 경우 `createBlankProject`로 새 ID의 빈 프로젝트를 만들어 `replaceProject(blank, false)`하고, 다음 렌더 전에 `projectRef.current`/`dirtyRef.current=false`를 동기 반영해 그 사이 실행될 수 있는 플러시·저장 핸들러도 삭제 ID를 보지 않게 했다. 삭제된 프로젝트를 제안 중이던 복구 다이얼로그 상태도 닫는다.
  - 복구 슬롯 정리는 `recoveryQueue.idle()`로 이미 큐에 들어간 쓰기를 기다린 뒤 `studio_recovery_load()`로 확인해 그 ID일 때만 직렬 큐의 `clear()`를 호출한다(다른 프로젝트의 복구 슬롯은 건드리지 않음).
  - `saveProject`는 삭제된 ID면 시작 전에 무시하고, 저장 IPC가 비행 중에 삭제된 경우 완료 뒤 `studio_project_delete(saved.id)`로 upsert를 되돌리고 성공 토스트·히스토리 교체·dirty 해제를 하지 않는다.
- **수정 전 실측 재현(browser, production preview `http://127.0.0.1:5932`, 1600×1000, MockCore/localStorage)**: 클립→Studio 진입, 프로젝트 저장(`project-50e38b3afaf04213`) 후 이름을 편집해 dirty로 만들고 프로젝트 다이얼로그에서 현재 프로젝트를 확인·삭제했다. 삭제 직후 편집기는 여전히 `data-studio-project="project-50e38b3afaf04213"`·`저장되지 않은 변경`(dirty true)이었고, 1.5초 뒤 `pinion.studio.draft.project-50e38b3afaf04213`와 `recoveryId=project-50e38b3afaf04213`이 재생성됐으며, `저장` 클릭 뒤 저장 프로젝트 목록에 삭제된 ID가 다시 나타났다(`delete-open-project-summary-before.json`, `delete-open-project-before.log`, `pass:false`).
- **수정 후 실측(browser, 같은 하네스)**: 삭제 직후 편집기 ID가 `project-e067d47a33134bf5`(새 빈 프로젝트)로 바뀌고 이름 `새 프로젝트`·`저장했어요`·dirty false, 저장 프로젝트 0·드래프트 0·복구 슬롯 null(오류 0). 1.5초 자동저장 창 뒤에도 드래프트·복구 슬롯이 삭제 ID로 재생성되지 않았다. 다이얼로그를 닫고 `저장`을 누르면 저장 프로젝트 목록에는 새 ID만 생기고 삭제된 ID는 부활하지 않았다(`delete-open-project-summary-after.json`, `delete-open-project-after.log`, `pass:true`). 이미 자동저장이 실행돼 삭제 ID의 드래프트 키와 복구 슬롯이 생긴 상태(`PRE_AUTOSAVE=1`)에서도 삭제 직후 드래프트 0·복구 슬롯 null이 유지되고 1.5초 뒤에도 재생성되지 않았으며, 재저장은 새 ID만 저장했다(`delete-open-project-summary-autosaved-after.json`, `delete-open-project-autosaved-after.log`, `pass:true`).
- **회귀 방지**: 계약 테스트 `E1: deleting the currently open project detaches the editor and prevents resurrection`을 추가해 삭제 ID 기억, 빈 프로젝트 전환·동기 dirty 해제, 자동저장/언마운트/`pagehide`/전환 보존 가드, 복구 다이얼로그 해제, stale/비행 중 저장의 가드와 재삭제를 단언했다. 기존 복구 큐 직렬화·삭제 드래프트 정리·확인 게이트 테스트도 새 구현에 맞춰 갱신됐다.
- **검증**: `PATH=/opt/node22/bin:$PATH npm test` **157/157 pass**, `npx tsc --noEmit` 통과(출력 0), `npm run build` 통과. 로그: `/mnt/ssd120/evidence/fullmoon-studio/delete-open-project-npm-test.log`, `delete-open-project-tsc.log`, `delete-open-project-build.log`; 실측 하네스 `delete-open-project-evidence.mjs`.
- **한계(정직)**: 브라우저 실측은 MockCore/localStorage 경로다. Tauri 네이티브 IPC 경로는 같은 React 핸들러를 타지만 별도 실기 실측은 하지 않았다. "삭제 후 수동 재저장으로 ID 부활"은 실측으로 재현·확인했고, 저장 IPC가 삭제와 정확히 겹치는 비행 중 경합은 MockCore의 30ms 지연 때문에 브라우저에서 결정적으로 재현하지 못해 코드 가드와 계약 테스트로만 덮었다.

### 경계 수정: 미디어 빈 배치 가져오기에서 손상·0바이트·미지원 파일이 유효 파일까지 버리던 문제 (2026-12-30)

- **원인**:
  - 네이티브 `import_media_in`이 배치의 첫 실패에서 `Err`로 조기 반환해, 여러 파일을 한 번에 드롭·선택했을 때 0바이트·손상·미지원 파일 1개가 같은 배치의 정상 영상·이미지·오디오를 전부 버렸다(레지스트리 저장 전 반환). 예: 배치 중간의 `empty.mp4` 하나 때문에 `ffprobe could not read …/empty.mp4`로 전체 IPC가 실패했다.
  - 브라우저/MockCore `importBrowserFiles`는 `mediaElementMetadata`/`imageMetadata`의 `onerror`·타임아웃을 10초·1920×1080·`hasAudio: true` 가짜 메타데이터로 성공 처리해 0바이트·손상 `.mp4`/이미지를 정상 자산으로 등록했고, 미지원 파일은 filter로 조용히 버린 뒤 아무 안내도 하지 않았다(토스트는 "4개 미디어를 가져왔어요." 성공).
- **수정**:
  - Rust: `StudioMediaImportResult { assets, rejected }`, `StudioMediaRejection { name, path, reason }`, `StudioMediaRejectReason { Missing, NotAFile, Unsupported, Empty, Unreadable }`을 추가하고 `studio_media_import` 반환을 구조체로 바꿨다. `import_media_in`은 경로별로 canonicalize·metadata(is_file)·extension·0바이트·ffprobe를 검사해 실패 항목을 이유와 함께 `rejected`에 넣고 `continue`한다. 유효 자산이 있을 때만 레지스트리를 저장하고, 전부 거부된 배치도 `Ok({ assets: [], rejected: [...] })`로 이유를 돌려준다(1000개 초과만 시스템 오류).
  - TS 계약: `types.ts`의 `StudioMediaImportResult`/`StudioMediaRejection`/`StudioMediaRejectReason`, `bindings.ts`·`tauriCore.ts`·`mockCore.ts` 시그니처를 같은 모양으로 갱신. `mockCore.studio_media_import`는 `assetKindForMime`으로 미지원 확장자를 거부하고(기존에는 모르는 파일을 video로 기본 처리) `{ assets, rejected }`를 반환한다.
  - 브라우저: `mediaElementMetadata`/`imageMetadata`가 `{ ok: true, ... } | { ok: false }`를 반환해 `onerror`·타임아웃·비정상 duration·0×0 이미지를 더 이상 가짜 10초/1920×1080 자산으로 바꾸지 않는다. `importBrowserFiles`는 확장자 미지원→`unsupported`, `file.size === 0`→`empty`, 디코드 실패→`unreadable`로 `rejected`에 넣고 blob URL을 해제하며, `<video>`에 영상 크기 없이 duration만 있는 오디오 전용 컨테이너(HE-AAC `.mp4`)는 네이티브 `effective_asset_kind()`처럼 audio로 재분류한다. `importNativePaths`/`importFromPicker`도 결과 구조체를 반환한다.
  - UI: `ClipStudio`의 4개 가져오기 경로(네이티브 드롭, OS 피커, 브라우저 드롭, 파일 input)가 단일 `applyImport(result)`를 타서 자산 추가 뒤 `assets`/`rejected`에 따라 성공(`importedFmt`)·부분 성공(`importedSkippedFmt`, info: n개 가져오고 skipped개 건너뜀)·전부 거부(`importRejectedFmt`, error)를 표시한다. 구 `addAssets`(전부 성공 토스트)를 제거하고 ko/en 키를 2개씩 추가했다.
- **수정 전 실측 재현**:
  - Rust `cargo test studio::tests::media_import_batch_skips_unusable_files_and_keeps_valid_ones`(수정 전 코드): `valid.png`/`empty.mp4`/`valid.mp4`/`corrupt.mp4`/`notes.txt`/`valid.wav` 6개 배치에서 `Invalid("ffprobe could not read …/empty.mp4")`로 실패 — 유효 3개도 미등록(`media-import-boundary-cargo-before.log`).
  - browser(production preview `http://127.0.0.1:5932`, 1600×1000, MockCore): `valid.png`(64×64)·`valid.mp4`(640×360)·`valid.wav`(오디오)에 `empty.mp4`·`corrupt.mp4`·`notes.txt`를 섞어 파일 input으로 넣으면 빈/손상 mp4가 **1920×1080 · 영상** 가짜 자산 2개로 추가되고 토스트는 "5개 미디어를 가져왔어요."(성공), `notes.txt`는 무음. 모두 불량인 드롭(empty/corrupt/txt 3개)도 가짜 2개 추가 + "2개 미디어를 가져왔어요." 성공 토스트(`media-import-boundary-summary-before.json`, `media-import-boundary-before.log`, `pass:false`).
- **수정 후 실측**:
  - 같은 Rust 테스트: `assets = [valid.png, valid.mp4, valid.wav]`(kind Image 64×64 / Video / Audio), `rejected = [empty.mp4: Empty, corrupt.mp4: Unreadable, notes.txt: Unsupported]`, 레지스트리에는 유효 3개만 저장. 전부 불량 배치(`empty.mp4`, `corrupt.mp4`, `notes.txt`, `does-not-exist.mp4`)는 `assets = []`와 `[Empty, Unreadable, Unsupported, Missing]`, 레지스트리 불변(`media-import-boundary-cargo-after.log`).
  - browser 같은 하네스: 같은 혼합 배치에서 정상 3개만 등록(64×64 이미지·640×360 영상·오디오), info 토스트 "3개 미디어를 가져왔어요. 3개 파일은 비어 있거나 손상되었거나 지원하지 않아 건너뛰었어요.", 콘솔/페이지 오류 0. 전부 불량 드롭은 새 자산 0 + error 토스트 "가져올 수 있는 미디어가 없어요. 3개 파일이 비어 있거나 손상되었거나 지원하지 않는 형식이에요."(`media-import-boundary-summary-after.json`, `media-import-boundary-after.log`, `pass:true`).
- **회귀 방지**: Rust `media_import_batch_skips_unusable_files_and_keeps_valid_ones`(혼합 배치 + 전부 불량 배치 + 레지스트리 불변), 계약 테스트 `E1: media-bin import rejects empty/corrupt/unsupported files per entry without dropping valid ones`(Rust 구조체·사유·저장 조건, TS 타입·bindings·mockCore, 브라우저 가짜 메타데이터 제거·`file.size === 0`·unsupported·revoke, `applyImport` 4경로·토스트 키) 추가.
- **검증**: `PATH=/opt/node22/bin:$PATH npm test` **158/158 pass**(신규 1개), `npx tsc --noEmit` 통과(출력 0), `npm run build` 통과. Rust: `cargo test studio::tests` **26 passed / 0 failed / 13 ignored**, 전체 `cargo test` **128 passed / 0 failed / 21 ignored**. 로그: `/mnt/ssd120/evidence/fullmoon-studio/media-import-boundary-{npm-test,tsc,build,cargo-before,cargo-after,cargo-studio,cargo-full}.log`, 하네스 `media-import-boundary-evidence.mjs`.
- **한계(정직)**: 브라우저 실측은 MockCore/blob 경로이고 드래그&드롭은 합성 `DataTransfer` 이벤트다. 네이티브 Tauri IPC는 실제 ffmpeg/ffprobe와 스크래치 레지스트리를 쓰는 Rust 함수 단위 테스트(`import_media_in`)로만 검증했고 Tauri 창에서 OS 파일 드롭을 직접 실측하지는 않았다. 대용량(수백 MB) 파일에서 3.5초 메타데이터 타임아웃이 정상 파일을 `unreadable`로 거부할 가능성은 미검증이다.

### 실결함 수정: 진행 중인 내보내기 취소 불가 및 임시 렌더 산출물 누수 (2026-12-30)

- **원인**: `ExportDialog`가 렌더 중 모든 버튼(닫기·프리셋·내보내기)을 비활성화하고, Rust `studio_render`에는 진행 중인 FFmpeg를 중단할 명령이 없었다. 또한 렌더는 `renders/<job>/` 스크래치 디렉터리와 목적지 옆 `.fullmoon-render-<uuid>.mp4` 임시 파일을 만든 뒤 성공 시에만 교체했는데, 취소·중단·실패 경로에서는 둘 다 정리하지 않아 장시간 내보내기를 멈출 방법이 없고 부분 MP4와 작업 디렉터리가 남았다.
- **수정 전 실측 재현**:
  - 브라우저(MockCore, `http://127.0.0.1:5933/?studio=stress`, 1600×1000): 내보내기 시작 후 `running=true`, `닫기`·프리셋·`취소`를 포함한 모든 버튼이 `disabled=true`였고 `hasCancelCommandSurface=false`였다. 비활성 `취소`를 클릭해도 `running=true`가 유지됐으며 0.8초 뒤 `result=true`로 완료됐다(`render-cancel-probe-before.json`).
  - Rust/FFmpeg 실제 `render_core`: 진행률 45% 시점에 중단하면 `outputExists=false`인데도 목적지 옆 `.fullmoon-render-c60342c406f6405eb856091bdd668816.mp4`와 `renders/cancel-repro-d960207b/` 작업 디렉터리가 남았다(`render-cancel-backend-before.json`).
- **수정**:
  - Rust `studio.rs`에 `RenderCancel`(watch 채널) 레지스트리와 `Error::Cancelled`를 추가하고, `studio_render`에 선택적 `render_id` 인자를 연결했다. 새 Tauri 명령 `studio_render_cancel(render_id)`는 해당 렌더의 취소 신호를 보낸다.
  - 취소 신호를 AAC true-peak 프로브, GPU 인코더 probe, GPU 1-pass 루프, 소프트웨어 1/2-pass 루프, `run_ffmpeg_pass`의 자식 프로세스 대기에 전달한다. 취소 시 FFmpeg 자식 프로세스를 `kill().await` 후 `wait().await`로 회수하고 `render cancelled` 오류로 반환한다.
  - `RenderScratchGuard`가 렌더 실패·취소 시 추적 중인 `.fullmoon-render-*.mp4`와 `renders/<job>/`를 `Drop`에서 제거한다. 성공적으로 최종 파일을 교체하고 클립을 등록한 뒤에만 `disarm()`해 기존처럼 `filter_graph_path` 진단용 작업 디렉터리는 보존한다. 기존 목적지 파일은 최종 원자적 교체 전까지 건드리지 않는다.
  - TS 계약(`bindings.ts`·`tauriCore.ts`·`mockCore.ts`)에 `renderId`와 `studio_render_cancel`을 추가했다. MockCore는 취소된 렌더를 `"render cancelled"`로 끝내고 클립 보관함에 등록하지 않는다.
  - `ClipStudio` 내보내기 다이얼로그는 렌더 중 실제 `렌더 취소` 버튼을 활성화하고 `렌더를 중지하는 중…` 상태를 표시한다. 취소 후 결과·오류를 비우고 정리 안내 토스트를 띄우며, 다이얼로그를 닫지 않고 같은 설정으로 바로 재시도할 수 있다. ko/en 문구 키 4개를 추가했다.
- **수정 후 실측**:
  - 브라우저 같은 하네스: 렌더 중 `렌더 취소` 버튼이 `disabled=false`로 노출되고, 클릭 뒤 `running=false`·`result=false`·`error=false`와 토스트 "렌더링을 취소했어요. 임시 파일을 정리했습니다."를 확인했다. 같은 다이얼로그에서 재시도하면 `result=true`로 완료됐고 콘솔/페이지 오류는 0건이었다(`render-cancel-probe-after.json`, `render-cancel-ui-probe.log`, `pass:true`).
  - Rust/FFmpeg `cancelled_render_kills_ffmpeg_and_removes_scratch_outputs`: 실제 1920×1080 60fps 60초 타임라인 렌더가 진행률을 낸 뒤 레지스트리 경로의 취소 명령으로 **3.2초** 만에 종료됐다. 결과는 `error="render cancelled"`, 기존 목적지 파일 보존 `true`, `partialOutputs=[]`, `leftoverJobDirs=[]`였다(`render-cancel-backend-after.json`).
- **회귀 방지**:
  - Rust `cancelled_render_kills_ffmpeg_and_removes_scratch_outputs`: 실제 FFmpeg 인코딩 중 취소, 기존 목적지 보존, 부분 MP4·작업 디렉터리 0개, 20초 이내 종료를 단언한다.
  - TS 계약 `E4: in-flight export can be cancelled and discard partial scratch artifacts`: 새 Tauri 명령 등록(14→15개), `renderId` 배선, MockCore 취소·클립 미등록, UI 취소 버튼·재시도 문구, Rust 취소 레지스트리·프로세스 kill·스크래치 가드를 단언한다.
- **검증**: `PATH=/opt/node22/bin:$PATH npm test` **159/159 pass**(신규 계약 1개 포함), `npx tsc --noEmit` 통과(출력 0), `npm run build` 통과, `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-studio/cargo-target cargo test -j 2 studio::tests` **27 passed / 0 failed / 13 ignored**. 로그: `/mnt/ssd120/evidence/fullmoon-studio/render-cancel-{npm-test,tsc,build,cargo-studio}.log`, 하네스 `render-cancel-ui-probe.mjs`.
- **한계(정직)**: UI 실측은 MockCore + headless Chromium이고, 실제 FFmpeg 취소·임시파일 정리는 Rust 실렌더 테스트로 검증했다. Tauri 명령 등록과 IPC 배선은 컴파일·계약 테스트로 확인했지만 WebKitGTK 네이티브 창에서 취소 버튼을 직접 클릭하지는 않았다. 취소는 협력적 체크포인트 방식이라 FFmpeg 인코딩 구간에서는 즉시(수초 내) 멈추지만, 녹화 대기(`performance::idle`)나 미디어 메타데이터 preflight 같은 비인코딩 구간에서는 다음 체크포인트에서 반영된다.

### 파이프라인 결함 수정: 같은 시각 키프레임 중복이 FFmpeg 키프레임 후속 구간을 지우던 문제 (2026-12-30)

- **감사 범위와 선정 사유**:
  - 64트랙×4클립(256클립) stress fixture를 headless Chromium 160(1600×1000, `http://127.0.0.1:5933/?studio=stress`)에서 실측했다. 초기 DOM은 **8/64 트랙·24/256 클립·1,361노드**로 가상화가 유지됐고, idle **60.9fps(16.43ms)**, 수평 스크롤 **60.4fps**, 실제 ruler 마우스 스크럽 **60.1fps(p95 16.7ms, >33ms 0)**였다. 수직 스크롤은 **50.2fps(19.93ms, p95 33.4ms, >33ms 9회)**로 가장 느린 UI 구간이었지만 출력 정합성 오류는 없었다(`timeline-bench-2026-12-30.json`). 모델 마이크로벤치도 148,040B stress JSON에서 `normalizeProject` 1.265ms, `updateClip` 1.45ms, `updateKeyframe` 3.695ms로 정규화 비용이 지배적이지 않았다(`model-effects-microbench-2026-12-30.json`).
  - 고급 효과의 UI→Rust 경로(키프레임 easing, PiP, 크로마키, 블렌드, 오디오 normalize/fade/ducking)를 계약·그래프 테스트와 함께 감사했다. `filter_graph_plan_exercises_every_effect_path`와 `audio_mix_contract_matches_preview_gain_model`은 통과했고, 실제 파이프라인 결함으로 **같은 시각의 키프레임이 FFmpeg keyframe expression의 이후 구간을 통째로 지우는 문제**를 선택했다. 수직 스크롤 50fps는 성능 저하였지만 프리뷰/내보내기 결과를 왜곡하는 키프레임 결함보다 영향이 낮다고 판단했다.
- **원인**:
  - `launcher/src/studio/model.ts`의 `addKeyframeAt()`은 현재 재생 위치(로컬 시간)에 이미 키프레임이 있어도 새 키프레임을 append했다. Inspector에서 같은 위치에 `현재 위치에 키프레임`을 다시 누르면 동일 `at`의 키프레임이 2개 생기고, `keyframeId`는 먼저 찾은 중복을 가리켰다.
  - 프리뷰 `transformAt()`은 동일 시각 중복 중 뒤쪽 항목으로 다음 구간을 보간하지만, Rust `keyframe_value_expr_with_var()`는 역순으로 `if(lt(t,gb), segment, expr)`를 만들다가 `gb - ga < 0.0001`인 zero-span에서 `expr = vb`로 기존 `expr`을 덮어썼다. 이 때문에 중복 시각 **이후의 모든 키프레임 구간과 최종값이 FFmpeg 그래프에서 사라졌다**.
- **수정 전 재현**:
  - TS 신규 계약 테스트 2개가 `0 passed / 2 failed`: 같은 시각에 두 번째 add가 4번째 키프레임을 만들고 원본 프로젝트를 반환하지 않았으며, `normalizeProject`도 `[0,1,1,2]`를 그대로 남겼다(`keyframe-duplicate-unit-before.log`).
  - Rust 신규 테스트 `duplicate_keyframe_times_do_not_collapse_following_render_segments` 실패. 키프레임 `[0s:1x, 1s:2x, 1s:2x, 2s:4x]`에 대해 정상 expression은 1→2초 구간 `2x→4x`를 포함하지만, 수정 전 생성식은 `if(lt(t,0),...,if(lt(t,1),...,2.000000))`으로 t≥1초에서 2x에 고정됐다(`keyframe-duplicate-rust-before.log`). 즉 t=1.5초 프리뷰는 3.0x, FFmpeg 내보내기는 2.0x로 갈라졌다.
- **수정**:
  - TS `KEYFRAME_TIME_EPSILON = 0.001`(1ms)을 추가하고, `addKeyframeAt()`이 같은 시각(±1ms)의 기존 키프레임을 찾으면 새 키프레임을 만들지 않고 기존 id를 반환하며 원본 프로젝트를 그대로 돌려준다(Undo/dirty 변화 없음). `normalizeProject()`는 저장·가져오기 키프레임을 정렬한 뒤 같은 시각의 중복을 뒤쪽 키프레임으로 정규화한다.
  - Rust `normalize_project()`도 같은 1ms 기준으로 중복 시각을 뒤쪽 키프레임만 남기도록 정규화한다. `keyframe_value_expr_with_var()`는 expression을 만들기 전에 정렬된 키프레임의 동일 시각을 제거하고, zero-span 방어 분기에서 더 이상 `expr`을 덮어쓰지 않는다.
  - 회귀 테스트: TS `E3: adding a keyframe at an existing time reuses it instead of creating a duplicate`, `E3: persisted duplicate keyframe times are canonicalized before preview evaluation`; Rust `duplicate_keyframe_times_do_not_collapse_following_render_segments`.
- **수정 후 실측**:
  - Headless Chromium UI(`keyframe-duplicate-ui-probe.mjs`, MockCore stress, 1600×1000): 클립 선택 후 4.00초에서 키프레임 추가 → 칩 `[0.00초, 4.00초, 7.80초]` 3개. 같은 위치에서 다시 추가 → 여전히 3개, 중복 0, 페이지 오류 0(`keyframe-duplicate-ui-probe.json`, `invariant` 모두 `true`).
  - TS 대상 테스트 **2/2 pass**, Rust 신규 테스트 **1/1 pass**. 기존 `keyframe_interpolation_matches_linear_and_eased_curves`, `extension_allowlist_and_project_normalization` 회귀 테스트도 각각 1/1 pass.
  - 효과 그래프 감사 재확인: `filter_graph_plan_exercises_every_effect_path` **1/1 pass**, `audio_mix_contract_matches_preview_gain_model` **1/1 pass**.
- **검증**:
  - `PATH=/opt/node22/bin:$PATH npm test` → **161 passed / 0 failed** (`keyframe-duplicate-npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0 (`keyframe-duplicate-tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과 (`keyframe-duplicate-build.log`).
  - `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-studio/cargo-target cargo test -j 2 studio::tests::duplicate_keyframe_times_do_not_collapse_following_render_segments` → **1 passed** (`keyframe-duplicate-rust-after.log`). 추가 단일 회귀: interpolation, normalization, effect graph, audio contract 각각 **1 passed**.
  - 통합 요약: `/mnt/ssd120/evidence/fullmoon-studio/keyframe-duplicate-summary.json`.
- **한계(정직)**:
  - UI 실측은 MockCore + headless Chromium 160이고, Rust 검증은 생성 filter expression 계약과 기존 effect/audio graph 테스트다. 이번 결함에 대해 64트랙 실제 FFmpeg 재인코딩까지 새로 돌리지는 않았다.
  - 수직 스크롤 50.2fps는 이번 회차에서 수정하지 않은 잔여 성능 관찰이다. 가상화 자체는 8/64행·24/256클립으로 정상 동작했고, 수평 스크롤·스크럽은 60fps였다.

### 시각 결함 수정: 자막·스티커 색보정의 RGBA→YUV 손상과 drawtext 프리멀티플라이 (2026-12-30)

- **원인**:
  - `build_text_layer()`가 미디어용 `color_grade_chain()`을 재사용해 `drawtext`의 RGBA 출력에 `hue=s=0,eq=contrast=1.12`를 적용했다. FFmpeg 픽셀 포맷 협상이 `rgba(csp:gbr,pc) → yuva444p(csp:unknown) → rgba`로 자동 삽입(verbose `auto_scale_0/1`)돼 알파·휘도가 손상됐다.
  - 실측(pre-geometry 1.25s, graphic55/`#FF4D4D` on `#0B101F@0.878`, Mono): CSS 기준은 박스 `(3,3,3,a224)`·텍스트 `(113,113,113,a255)`인데, 수정 전 FFmpeg는 박스 `(0,0,0,a196)`·텍스트 최대 `(129,129,129,a255)`로 알파 224→196, 박스 RGB 3→0이 깨졌다. 회색 `#808080` 위 합성 박스도 CSS 기대 `(18,18,18)` 대신 `(30,30,30)`이었다.
  - `drawtext`의 `alpha='opacity'` 옵션은 페이드 구간에서 글자색을 알파만큼 프리멀티플라이해, 0.5s(불투명도 0.475)에 글자 straight RGB가 `(51,51,51)`까지 내려가 박스 `(0,0,0)` 위 대비가 **1.66:1**로 뭉갰다.
  - 반대로 TS 계약은 `color_grade_chain` 재사용을 "정상"으로 고정하고 있었다.
- **수정**:
  - Rust `graphic_color_grade_filters()`를 추가해 텍스트·자막·스티커 전용 등급 체인을 `gbrap16`(16-bit planar RGB)에서 적용한다. CSS `COLOR_PRESETS`와 같은 함수 순서(`Warm`: sepia→saturate→contrast, `Cool`: saturate→hue-rotate→contrast, `Vivid`: saturate→contrast, `Mono`: grayscale→contrast, `Cinematic`: contrast→saturate→sepia)를 `colorchannelmixer` 행렬과 `lutrgb` contrast로 재현하며 알파는 건드리지 않는다. 미디어용 `color_grade_chain()`은 그대로 둔다.
  - `build_text_layer()`는 `drawtext`를 불투명 흰색 커버리지 마스크(박스/글자 각각)로만 두 번 그리고 `alphaextract,format=gray`로 마스크를 뽑은 뒤, CSS straight 색상 소스와 `alphamerge`→`overlay=format=gbrp`로 합성한다. 박스 알파는 `colorchannelmixer=aa=…`, 글자 알파는 `alphamerge`가 담당하고 `drawtext alpha=`와 `@alpha` 색상 표기는 제거했다.
  - 등급은 기하 변환 전에 수행하고, scale/rotate가 있을 때만 `premultiply=inplace=1`→`zoompan`/`rotate`→`unpremultiply=inplace=1`로 주입해 리샘플링 가장자리와 straight RGB를 보존한다. opacity 키프레임은 기존 `opacity_chain()`(sendcmd+`colorchannelmixer aa`)을 그대로 쓴다. 사용하지 않게 된 `ff_color()` 제거.
  - TS `studio-contract.test.ts`: `color_grade_chain` 재사용 금지, 마스크/alphamerge/RGB-only 등급/premultiply→rotate→unpremultiply→setsar 순서, CSS `COLOR_PRESETS` 필터 문자열 일치를 검증한다.
- **수정 전/후 실측** (`caption-grade-summary.json`, `caption-grade-measure.py`):
  - 픽셀 포맷: before `rgba→yuva444p→rgba`, after `gbrap→gbrap16le→gbrap`만(전 구간 YUV 0회).
  - 0.5s 페이드: before 박스 `(0,0,0,a37)`·글자 `(51,51,51,a70)` 대비 1.66:1 → after 박스 `(3,3,3,a106)`·글자 `(113,113,113,a121)` 대비 4.24:1.
  - 1.25s(pre-geometry): before 박스 `(0,0,0,a196)`·글자 `(129,129,129,a255)` → after 박스 `(3,3,3,a224)`·글자 `(113,113,113,a255)` = CSS Mono 기준과 정확 일치.
  - 1.25s `#808080` 합성: before 박스 `(30,30,30)` → after `(18,18,18)` = CSS `rgba(11,16,31,.878)`+Mono 기대값.
  - 1.5s(post-geometry rotate/zoom): before 박스 `(0,0,0,a196)` → after `(3,3,3,a224)`, 글자 최대 `(89,89,89)`.
  - 산출물: `caption-grade-before/after-{opacity,pregeo,postgeo,overgray}.{fc,log,rgba}`, `caption-grade-before-after-side-by-side.png`, `caption-grade-before-after-0.5s-side-by-side.png`, `caption-grade-css-swatches.{json,mjs,png}`(Chromium 159 기준), 실제 재렌더 `outputs/evidence-multitrack.{mp4,filter.txt}`·`-0.5s/-1.5s/-3.0s.png`.
- **검증**:
  - `PATH=/opt/node22/bin:$PATH npm test` → **161 passed / 0 failed** (`caption-grade-npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0 (`caption-grade-tsc.log`).
  - `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-studio/cargo-target FULLMOON_STUDIO_SCRATCH=/mnt/ssd120/build/fullmoon-studio/test-tmp cargo test -j 2` → **131 passed / 0 failed / 21 ignored** (`caption-grade-cargo-test.log`).
  - `cargo test -j 2 studio::tests::real_multitrack_render_evidence -- --ignored --nocapture` → **1 passed**, 실제 production 렌더 재생성. 동 테스트가 ignore 상태에서 방치돼 있던 ducking 창 기대값 `3.8500`을 현재 더킹 계약(비더킹 voice 클립 `second` 2.6–4.4s 포함)에 맞는 `4.4000`으로 복원했다.
- **한계(정직)**:
  - 64트랙 수직 스크롤 50.2fps(p95 33.4ms) 성능 병목은 다음 회차(아래 「64트랙 수직 스크롤 병목」 절)에서 별도 커밋으로 다뤘다.
  - CSS 기준은 Chromium 159 실측 swatch이며, macOS Safari/Firefox의 CSS filter 반올림은 ±1 차이 날 수 있다.

### 성능 수정: 64트랙 타임라인 수직 스크롤의 행 마운트 비용 (2026-12-30)

- **원인**:
  - 수직 스크롤은 160px/프레임(≈3.3행)마다 가상 트랙 윈도가 이동해 `TrackRow`와 `ClipCard`가 매 프레임 새로 마운트·언마운트된다. CPU 프로파일에서 `removeChild` 70.9ms·`setAttribute` 58.5ms·스타일 적용(`Hp`) 47.8ms·React reconcile ~120ms가 2.5초 스크롤에서 지배적이었다(헤드리스 Chromium 159, 1600×1000, `?studio=stress`).
  - 오디오 행은 클립마다 waveform을 44개 `<i>`로 렌더해 행당 204노드(가시 8행 중 오디오 2행이 408노드)로 미디어 행(70노드)의 3배였다. 또 `TrackRow`마다 `timelineLength(project, 12)`로 256클립을 다시 훑었고, 캐시된 썸네일도 첫 렌더는 빈 값으로 그린 뒤 promise로 다시 그렸다.
  - `onScroll`은 가상 행 윈도가 그대로인 작은 스크롤·경계 클램프에서도 매번 `setViewport`로 타임라인 전체를 재렌더했고, `Icon`이 memo되지 않아 툴바 아이콘까지 매 커밋 다시 호출됐다.
- **수정**:
  - `cache.ts`: `FrameCache.peek()`(비변형 LRU 읽기)와 `PeakCache.load()`(진행 중 디코드 공유, 빈 결과는 캐시 안 함) 추가.
  - `StudioTimeline.tsx`: `Waveform`을 44개 `<i>`에서 44개 막대를 담은 단일 `<svg><path>`로 교체(동일 175×100 좌표·`preserveAspectRatio="none"`, CSS `.studio-wave`). `laneLength`를 `StudioTimeline`에서 `useMemo`로 한 번 계산해 `TrackRow`에 전달. `useFrameThumb`은 `studioFrameCache.peek()`로 첫 렌더부터 캐시 썸네일을 사용. `onScroll` rAF는 `virtualTrackWindow(old…)`/`(top…)`의 `start/end`가 같으면 이전 state를 반환해 재렌더를 생략. `Waveform`은 `studioPeakCache.load()`를 사용.
  - `Icon.tsx`: `export const Icon = memo(...)`로 동일 props 아이콘 재렌더 차단.
- **실측 전/후** (`timeline-scroll-summary.json`, `timeline-scroll-compare.mjs`):
  - DOM: 8/64 트랙·24/256 클립 유지, 전체 노드 **1354→1096(-19%)**, 오디오 행 노드 **204→75(-63%)**, waveform 노드 **264→24**.
  - 무부하(1×, 1600×1000, 6회 평균): 메인스레드 작업 **1797→1605ms(-11%)**, Script **544→473ms(-13%)**, RecalcStyle **380→325ms(-14%)**, Layout **248→233ms(-4%)**. vsync 상한 때문에 fps는 양쪽 59.4-59.6로 동일.
  - 2× CPU 스로틀(CDP `Emulation.setCPUThrottlingRate=2`, 2.5초 스크롤, 3회×3세트): before **41.7-43.2fps·mean 23.2-24.0ms·>33ms 13.7-15.7프레임**, after **48.8-51.4fps·mean 19.5-20.5ms·>33ms 6.7-8.0프레임** (+14~19% fps, >33ms 프레임 약 절반, 최악 프레임 55.6→50.0ms).
  - 시각 회귀 없음: `timeline-scroll-before-after.png`(오디오 행 waveform before/after) 비교.
  - 원 관측치(`timeline-bench-2026-12-30.json`, 호스트 부하 중): 50.2fps·p95 33.4ms·>33ms 9/127. 이 머신의 무부하 재현은 before 59.4fps로 부하 영향이 컸고, 그래서 부하를 모사한 2× 스로틀 비교를 함께 기록했다.
- **검증**:
  - `PATH=/opt/node22/bin:$PATH npm test` → **162 passed / 0 failed** (`timeline-scroll-npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0 (`timeline-scroll-tsc.log`).
  - `npm run build` → 통과, index **492.78 kB / gzip 156.18 kB** (`timeline-scroll-build.log`).
  - `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-studio/cargo-target FULLMOON_STUDIO_SCRATCH=/mnt/ssd120/build/fullmoon-studio/test-tmp cargo test -j 2` → **131 passed / 0 failed / 21 ignored** (`timeline-scroll-cargo-test.log`, Rust 무변경).
  - 신규 TS 계약 `E2c: timeline vertical scroll reuses frame/peak caches and keeps row DOM small` — `peek` 비변형성, `PeakCache.load` 3중 동시 호출 1회 디코드, 빈 결과 비캐시, waveform 단일 SVG 경로, `laneLength` 전달, `onScroll` bail-out, `memo(Icon)` 단언.
- **한계(정직)**:
  - 실측은 MockCore stress fixture + headless Chromium 159이며, Tauri WebKitGTK·실제 FFmpeg 썸네일 디코드 부하는 별도다. 실제 Tauri에서는 `core.studio_frame` 비용이 더 크므로 스크롤 중 thumbnail 요청 지연 같은 후속 최적화 여지가 있다.
  - 2× 스로틀 수치는 CPU 부하를 모사한 상대 비교이며 실제 저사양 기기 벤치가 아니다.

### 성능 수정: 타임라인 스크롤·스크럽 중 썸네일 디코드 폭주 억제 (2026-12-30)

- **원인**:
  - 64트랙 타임라인은 수직 스크롤 중 가상 행이 160px/프레임(≈3.3행)씩 교체되며 `TrackRow`/`ClipCard`가 연속 마운트된다. 각 새 `ClipCard`의 `useFrameThumb` effect가 캐시 미스일 때 즉시 `studioFrameCache.getOrLoad(... core.studio_frame)`를 호출해, 스크롤 제스처 중간에 디코드 요청이 몰렸다. 실제 Tauri의 `studio_frame`은 캐시 미스마다 FFmpeg 프레임 추출 명령을 실행하므로 4코어 저사양 호스트에서 CPU 경합을 키운다(Rust 무변경).
  - 룰러 스크럽은 `onSeek`만 호출하고 스크롤과 공유하는 요청 게이트가 없었다. 행이 언마운트되거나 가로 뷰포트 밖으로 밀려도 이미 큐잉된 로더를 취소할 수단이 없었고, 스크롤과 스크럽이 겹치면 두 상호작용 중에도 신규 요청이 시작될 수 있었다.
  - 기본 `?studio=stress` fixture는 모든 트랙이 `base.sourceStart = n * 4.2`를 공유해 `FrameCache` 키가 대부분 겹치고, 실제 캐시 미스 폭주를 숨긴다. 재현 시에만 브라우저 전송 중인 `/src/studio/model.ts`를 `base.sourceStart = n * 4.2 + index * 0.37`로 치환해 트랙별 썸네일 타임스탬프를 고유하게 만들었다(레포 소스 무변경).
- **수정(TS/UI 한정, Rust 무변경)**:
  - `launcher/src/studio/cache.ts`: `FrameRequestScheduler` 추가. 동시 디코드 상한 `concurrency`, 디코더 시작 간격 `gapMs`, 제스처 종료 후 유휴 대기 `idleMs`를 관리한다. `hold("scroll", idleMs)`는 연속 스크롤 이벤트마다 유휴 창을 연장하고, `hold("scrub")`/`release("scrub")`는 포인터 드래그를 명시적으로 묶는다. 두 홀드가 겹치면 모두 해제되고 유휴 시간이 지나야 큐를 배출한다. 취소 함수는 아직 시작하지 않은 요청을 `queue`/`deferred`에서 제거하고, 로더 직전 `gate`를 다시 평가하며, `clear()`는 언마운트 시 타이머·대기열을 모두 폐기한다. `wake()`는 줌·리사이즈 뒤 게이트 대기 작업을 재평가한다.
  - `launcher/src/screens/StudioTimeline.tsx`: `useFrameThumb`은 캐시된 프레임은 `studioFrameCache.peek()`로 즉시 그리고, 캐시 미스만 스케줄러에 등록한다. 실행 직전 `thumbViewportRef`의 라이브 `scrollTop`/`scrollLeft`/`pps`로 행과 클립이 실제 뷰포트 안인지 확인해 오버스캔 행·이탈 클립은 디코드하지 않는다. 언마운트 시 `cancel()`과 `live=false`로 stale 결과 반영을 막는다. 타임라인은 `THUMB_IDLE_MS=140`, `THUMB_DECODE_CONCURRENCY=2`, `THUMB_DECODE_GAP_MS=16`으로 하나의 스케줄러를 공유한다.
  - `onScroll`은 rAF 커밋 전에 라이브 뷰포트를 갱신하고 스크롤 홀드를 연장한다. 룰러 `onPointerDown`에서 `hold("scrub")`, `onPointerUp`/`onPointerCancel`/`onLostPointerCapture`에서 `release("scrub")`를 호출한다. `pps`·뷰포트 크기 변경과 언마운트에서 각각 `wake()`·`clear()`를 실행한다. 스크롤 프레임마다 행을 다시 렌더하는 `thumbVisible` 류 렌더 prop은 두지 않았다.
  - `launcher/scripts/studio-contract.test.ts`: `E2d`(스크롤/스크럽 디바운스·동시성/간격·취소·언마운트 정리·게이트·`wake`), `E2e`(타임라인 배선·실행 직전 뷰포트 게이트·stale 결과 무시·렌더 prop 부재) 계약 단언 추가.
- **실측 전/후** (`timeline-thumb-scheduler-summary.json`, `timeline-thumb-scheduler.log`, `timeline-thumb-scheduler-compare.mjs`):
  - 환경: Intel i5-4460 4코어, Linux, Node v22.23.5, headless Chrome 160.0.8195.19, 1600×1000, 2× CDP CPU 스로틀, 64트랙×4클립 `?studio=stress`, 2.5초 수직 스크롤(160px/rAF), 1.2초 정착 대기, 전/후 교대 순서 3쌍 평균. 호스트 공동 부하(loadavg ≈9.7)가 있었음.
  - `core.studio_frame` 호출: 수정 전 **105회/스크롤**(전 run 105회) → 수정 후 **0회/스크롤**, 정착 후 **15회**(마지막 가시 클립만 디코드, 첫 호출까지 평균 **169ms**). 6ms 합성 디코더 비용 조건도 **104.7→0회**, 정착 후 **13회**(첫 호출 평균 **191ms**).
  - 원 MockCore(합성 비용 없음) 2× 스로틀: fps **21.03→26.03**, 프레임 평균 **47.13→39.37ms**, p95 **83.33→66.63ms**, >33ms 프레임 비율 **67.0%→41.6%**. 최대 프레임은 **111.17→111.13ms**로 유의차 없음(수정 후 1회 183.4ms 이상치).
  - 6ms 합성 디코더 비용(2× 스로틀): fps **18.9→25.53**, 프레임 평균 **53.10→38.77ms**, p95 **105.53→61.13ms**, >33ms 비율 **62.2%→45.8%**, Scroll `ScriptDuration` **1608.1→1173.1ms(-27%)**. 정착 후 작업량은 **74.0→279.2ms**로 늘었는데, 이는 스크롤 중 디코드를 제거해 유휴 후로 의도적으로 이동한 비용이다.
  - 스크럽+겹침 스크롤(6ms 합성, 2쌍 평균): 수정 전 **102회** → 수정 후 **스크럽·스크롤 중 0회**, 스크롤 종료 후에도 포인터를 누르고 있는 동안 **0회**, 포인터 해제 후 **12회**. 정착 후 가시 비오디오 클립(12~15개)의 썸네일 노드 준비율은 전/후 모두 **100%**였고, 페이지/콘솔 오류는 0이었다.
- **검증**:
  - `npm test` → **164 passed / 0 failed** (`timeline-thumb-scheduler-npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0 (`timeline-thumb-scheduler-tsc.log`).
  - `npm run build` → 통과, index **496.78 kB / gzip 157.37 kB** (`timeline-thumb-scheduler-build.log`).
  - `git diff --check` → 통과. Rust 파일은 변경하지 않았다.
- **한계(정직)**:
  - 실측은 MockCore + headless Chromium이며 Tauri WebKitGTK·실제 FFmpeg 썸네일 디코드를 구동한 수치가 아니다. 6ms 동기 busy-wait은 디코더 CPU 경합을 드러내기 위한 합성 비용 모델이고, 2× CDP 스로틀도 저사양 체감을 모사한 상대 비교다.
  - 호스트의 공동 부하(loadavg ≈9.7)로 절대 프레임 타임은 흔들렸다. 전/후 순서를 교대한 3쌍 평균과 p95를 사용했으며, 수정 후에도 간헐적 100ms대 프레임이 남았다.
  - `core.studio_frame` 계약에는 요청 취소 핸들이 없어 이미 시작된 IPC/FFmpeg 1건은 중단하지 못한다. 이번 수정은 **아직 시작하지 않은 요청의 폐기**, 동시 2개 상한, 결과 무시(`live`), 뷰포트 게이트로 폭주를 막는다.
  - 가시 썸네일 준비율은 `useFrameThumb`가 URL을 확보해 `.studio-clip-thumb` 노드를 렌더한 비율로 측정했다. MockCore의 SVG data URL을 CSS 픽셀로 검증하지는 않았다.

### 실결함 수정: 포인터가 취소된 타임라인 드래그가 편집을 커밋하던 문제 (2026-12-30)

- **원인**:
  - `StudioTimeline.tsx`의 `beginDrag()`가 `pointerup`과 `pointercancel`에 같은 `onUp` 핸들러를 등록했다. OS/터치 인터럽트, 스크롤 takeover 등으로 포인터가 취소되면 사용자는 드래그를 취소한 것인데도 마지막 transient `desiredStart`/`desiredDuration`을 `onMoveClip` 또는 `onTrimClip`으로 전달해 프로젝트와 Undo history를 영구 변경하고 dirty/autosave를 켰다.
  - 클릭만 한 경우의 no-op 보호(`moveClip`/`trimClip`이 같은 프로젝트를 반환하면 `mutate` 생략)는 이미 있었지만, 중간까지 이동한 뒤 `pointercancel`이 온 경우는 같은 프로젝트가 아니므로 그 방어를 우회했다.
  - 실측(수정 전): `?studio=stress`에서 클립을 120px 이동한 뒤 `pointercancel`하면 클립이 120px 이동한 상태로 남고 `dirty=true`, Undo 활성화됐다. 왼쪽 trim 핸들을 60px 이동한 뒤 `pointercancel`해도 시작점 +60px·폭 -60px가 커밋되고 dirty/Undo가 바뀌었다.
- **수정(TS/UI 한정, Rust 무변경)**:
  - `beginDrag()`의 종료 처리를 `finishDrag(commit: boolean)`로 통합하고, listener 제거·`setDrag(null)`·`dragRef.current = null`을 먼저 수행한 뒤 `if (!commit || !final) return;` 게이트를 통과할 때만 `onMoveClip`/`onTrimClip`을 호출한다.
  - `pointerup`은 `finishDrag(true)`, `pointercancel`은 `finishDrag(false)`에 각각 분리 등록했다. 포인터가 취소되면 선택 상태만 남고 transient 이동/트림은 원복되며, 이후 stray `pointermove`도 listener가 제거돼 재개되지 않는다. 정상 `pointerup` 커밋 동작은 그대로다.
  - `launcher/scripts/studio-contract.test.ts`: `E3: pointercancel aborts a clip drag/trim instead of committing transient geometry` 계약 테스트 추가. 모든 window listener 해제, transient state 초기화, `pointerup`/`pointercancel` 분리 배선, 모든 `onMoveClip`/`onTrimClip` 호출이 commit 게이트 뒤에 있음을 단언한다.
- **실측 전/후** (`timeline-pointercancel-before-after.json`, `timeline-pointercancel-before-after.log`, `timeline-pointercancel-probe.mjs`):
  - 환경: Intel i5-4460 4코어, Linux, Node v22.23.5, headless Chrome 160.0.8195.19, 1600×1000 dpr=1, 64트랙×4클립 `?studio=stress`, loadavg before 2.22 / after 1.96. 실제 UI 경로에 React `pointerdown` → window `pointermove` → window `pointercancel`을 dispatch하고 rAF 뒤 DOM·dirty·Undo 상태를 측정했다.
  - 클립 이동 취소(+120px): before **120px 커밋**, dirty `false→true`, Undo `disabled true→false` → after **0px(원위치)**, dirty `false`, Undo `disabled`, aria-label 원복.
  - 왼쪽 trim 취소(+60px): before **시작 +60px / 폭 -60px 커밋**, dirty `true`, Undo 활성 → after **이동 0px / 폭 변화 0px**, dirty `false`, Undo `disabled`.
  - 취소 후 stray `pointermove`: 전/후 모두 추가 이동 0px. `pointerup` 정상 커밋 대조군: 전/후 모두 120px 이동·dirty·Undo 활성으로 정상 동작. 페이지/콘솔 오류 0.
- **검증**:
  - `npm test` → **165 passed / 0 failed** (`timeline-pointercancel-npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0 (`timeline-pointercancel-tsc.log`).
  - `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-studio/cargo-target FULLMOON_STUDIO_SCRATCH=/mnt/ssd120/build/fullmoon-studio/test-tmp cargo test --offline -j 2 studio` → **29 passed / 0 failed / 13 ignored** (`timeline-pointercancel-cargo-studio.log`, Rust 무변경).
  - `git diff --check` → 통과. 테스트용 Vite/Chromium은 종료했다.
- **한계(정직)**:
  - 재현은 headless Chromium의 합성 `PointerEvent`로 React 위임 핸들러와 window listener 경로를 그대로 태웠다. OS 수준 터치/펜 취소나 Tauri WebKitGTK 엔진의 실제 이벤트 전달을 구동한 것은 아니지만, 수정 전후의 상태 전이·dirty·Undo·위치 차이는 동일 코드 경로에서 실측했다.
  - trim-end는 같은 `finishDrag` commit 게이트 뒤의 세 번째 분기이며 계약 테스트로 커버했지만, 브라우저 실측은 move와 trim-start 두 경로를 수행했다.

### 실결함 수정: 자동 크로스페이드 2초 상한이 FFmpeg 재정규화에서 3초로 늘어나던 문제 (2026-12-31)

- **원인**:
  - TS `normalizeProject()`는 같은 트랙에서 겹치는 두 클립의 자동 크로스페이드를 `Math.min(overlap, durationA, durationB, 2)`로 계산한다. 그래서 3초 겹침(자막 A `[0,4)`, B `[1,4)`)의 프리뷰 페이드는 A `[2,4)` fade-out·B `[1,3)` fade-in, 즉 **2초**다.
  - `render_core_with_cancel()`은 요청 프로젝트를 복제한 뒤 Rust `normalize_project()`를 다시 실행한다. 이 함수가 겹침만으로 `crossfade`를 재계산하면서 상한이 `.min(5.0)`이어서, 같은 3초 겹침이 export에서는 **3초** 페이드(A `[1,4)`, B `[1,4)`)로 바뀌었다.
  - 자막·스티커를 포함한 모든 시각 레이어가 `clip_fades()`를 공유하므로 프리뷰와 결과 영상의 페이드 시작·끝 시각과 각 프레임 불투명도가 어긋났다.
- **수정**:
  - `launcher/src/studio/model.ts`에 `MAX_AUTO_CROSSFADE = 2`를 공용 계약으로 노출하고 자동 크로스페이드 계산에 사용했다.
  - `launcher/src-tauri/src/studio.rs`에도 같은 값을 `MAX_AUTO_CROSSFADE: f64 = 2.0`으로 두고, 입력 `crossfade` clamp와 겹침 기반 재계산 상한 모두 이 상수를 쓰게 했다. TS/UI와 Rust의 2초 계약이 재정규화 뒤에도 유지된다.
  - 회귀 방지: TS `E3: overlapping captions use the same 2s auto-crossfade cap as FFmpeg`, Rust `overlapping_captions_keep_preview_crossfade_cap`, 실제 FFmpeg ignored 근거 테스트 `auto_crossfade_render_evidence`를 추가했다. Rust 단위 테스트는 정규화된 `crossfade == 2.0`과 필터 그래프의 `fade=t=in:st=1.0000:d=2.0000`·`fade=t=out:st=2.0000:d=2.0000`을 검증한다.
- **수정 전/후 실측** (`auto-crossfade-before.json`, `auto-crossfade-after.json`, `auto-crossfade-before.log`, `auto-crossfade-after.log`):
  - 환경: Linux, FFmpeg 7.1.5, 640×1000 H.264 30fps 5초, 자막 A `[0,4)`·B `[1,4)`(겹침 3초), 단독 트랙의 항상 불투명한 기준 자막 R로 H.264 밝기를 보정. 세 자막 모두 흰 배경 박스로 렌더해 중앙 40×40px 평균 휘도에서 alpha를 복원했다.
  - 필터 그래프: before `fade=t=out:st=1.0000:d=3.0000`·`fade=t=in:st=1.0000:d=3.0000` → after `fade=t=out:st=2.0000:d=2.0000`·`fade=t=in:st=1.0000:d=2.0000`.
  - `t=2.0s`(frame 60): 프리뷰 기대 A `1.000`·B `0.500` → before A **0.663**·B **0.325**, after A **1.000**·B **0.492**.
  - `t=2.5s`(frame 75): 기대 A `0.750`·B `0.750` → before A **0.494**·B **0.492**, after A **0.749**·B **0.749**.
  - `t=3.0s`(frame 90): 기대 A `0.500`·B `1.000` → before A **0.325**·B **0.663**, after A **0.494**·B **1.000**.
  - 세 시점 최대 alpha 오차 **0.337017 → 0.008287**. 결과 PNG는 `outputs/auto-crossfade-{before,after}-{2.0,2.5,3.0}s.png`, 실제 MP4·필터는 `outputs/auto-crossfade-{before,after}.{mp4,filter.txt}`.
- **검증**:
  - `PATH=/opt/node22/bin:$PATH npm test` → **166 passed / 0 failed** (`auto-crossfade-npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0 (`auto-crossfade-tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과, index **496.81 kB / gzip 157.39 kB** (`auto-crossfade-build.log`).
  - `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-studio/cargo-target FULLMOON_STUDIO_SCRATCH=/mnt/ssd120/build/fullmoon-studio/test-tmp cargo test --offline -j 2 studio` → **30 passed / 0 failed / 14 ignored** (`auto-crossfade-cargo-studio.log`).
  - 실제 FFmpeg 근거 테스트 before는 의도적으로 실패(그래프 `d=3.0000`), after는 통과했다. `git diff --check` 통과. 테스트용 Vite/Chromium은 띄우지 않았다.
- **한계(정직)**:
  - 픽셀 실측은 자막 2개·3초 겹침·640×1000/30fps H.264 한 조합이다. 스티커·미디어 레이어는 같은 Rust `normalize_project()`·`clip_fades()` 경로를 타지만 별도 픽셀 렌더로 반복하지 않았다.
  - 프리뷰 alpha는 브라우저 픽셀이 아니라 실제 TS `normalizeProject()`·`transitionAlpha()` 계약값을 사용했고, 결과 영상만 실제 FFmpeg 렌더에서 측정했다. H.264 기준 클립 보정으로 선형 합성 alpha를 복원했으며 ±0.009 이내 오차가 남았다.

### 실결함 수정: 미디어 아웃포인트 확장이 프리즈 상한과 duration 불변식을 깨뜨리던 문제 (2026-12-31)

- **원인**:
  - Inspector 프리즈 슬라이더와 `setClipFreeze()`는 프리즈를 **0..10초**로 제한하지만, `trimClip(..., "end", time)`은 미디어 클립도 현재 길이 + 3600초까지 늘릴 수 있었다. Inspector의 duration 입력도 3600초까지 허용했다.
  - 10초 비디오 클립을 아웃포인트 25초로 늘리면 `syncClipSpanToDuration()`이 `freeze = 15`를 계산하지만, 뒤이은 `normalizeProject()`가 `freeze`만 10으로 자르고 `duration = 25`는 그대로 두어 `duration != sourceSpan/speed + freeze`가 됐다. 저장된 프로젝트를 다시 정규화할 때도 같은 불일치가 남았다.
  - Rust `build_media_layer()`는 `tpad=stop_mode=clone:stop_duration={freeze}` 뒤에 `trim=duration={clip.duration}`을 적용한다. 따라서 프리뷰 타임라인은 25초까지 재생되지만 FFmpeg 미디어 레이어는 10초 소스 + 10초 프리즈 = **20초**에서 끝나, 마지막 5초가 익스포트에서 사라졌다. 오디오 클립도 같은 모델 불변성이 깨졌다.
- **수정**:
  - `model.ts`에 공용 `MAX_FREEZE = 10`과 `maxMediaClipDuration(clip) = sourceSpan / speed + MAX_FREEZE`를 추가했다.
  - `syncClipSpanToDuration()`이 `freeze`와 `duration`을 함께 클램프해 `duration == sourceSpan/speed + freeze`를 항상 유지하게 했다. `normalizeProject()`가 미디어/오디오 클립에 이 동기화를 적용하므로 저장·임포트된 불일치 행도 멱등하게 복구된다.
  - `trimClip()` 아웃포인트 상한, Inspector duration `max`/입력 클램프, 타임라인 trim-end 드래그 미리보기 상한, 프리즈 슬라이더 `max`가 모두 같은 `MAX_FREEZE`/`maxMediaClipDuration()` 계약을 쓰도록 맞췄다. 텍스트·스티커·이미지 클립은 기존 확장 동작을 유지한다.
  - 회귀 테스트 `E3: media duration edits cannot outlive the capped tail freeze` 추가: trim-end 25초, Inspector duration 25초, 2배속(15초 상한), 잘못된 저장 행 복구·멱등성, 오디오 동일 불변식, 텍스트 대조군, UI 상한 계약을 검증한다.
- **수정 전/후 실측** (`freeze-cap-before.json`, `freeze-cap-after.json`, `freeze-cap-ffmpeg.json`, `freeze-cap-ffmpeg.log`, `freeze-cap-probe.mjs`, `freeze-cap-ffmpeg.sh`):
  - 10초 1× 비디오에 아웃포인트 25초: before `duration=25, sourceSpan=10, freeze=10`(불변식 오차 5초, Rust 미디어 레이어 기대 20초) → after `duration=20, sourceSpan=10, freeze=10`(오차 0초, 레이어 20초).
  - Inspector duration 25초 입력과 `duration=25, sourceSpan=10, freeze=20` 저장 행 정규화도 동일하게 **25→20초**로 복구됐고, 재정규화 결과는 바이트 동일(멱등)했다. 2× 속도에서는 상한이 `10/2 + 10 = 15초`로 속도에 맞게 줄었고, 오디오도 20초/프리즈 10초로 일치했으며 텍스트 대조군은 25초를 유지했다.
  - 실제 FFmpeg 7.1.5에서 Rust `build_media_layer()`와 같은 체인(`trim 10s → tpad 10s → trim clip.duration`)을 1fps로 실행: before 요청(25초)의 미디어 레이어는 **20프레임 = 20초**에서 끝났고(타임라인 25초와 5초 불일치), after 요청(20초)도 20초로 끝나 일치했다.
- **검증**:
  - `PATH=/opt/node22/bin:$PATH npm test` → **167 passed / 0 failed** (`freeze-cap-npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트 (`freeze-cap-tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과, `index-4UDzeMIG.js` **497.12 kB / gzip 157.52 kB** (`freeze-cap-build.log`).
  - `git diff --check` 통과. Rust 무변경. 이번 회차에는 Vite/Chromium을 띄우지 않았고 테스트 프로세스 잔류도 없다.
- **한계(정직)**:
  - 이번 결함은 순수 모델·UI 상한·필터 계약의 산술 불일치이므로 브라우저 픽셀 비교 대신 모델 실측과 실제 FFmpeg 체인 실행으로 확인했다. 실제 Tauri 창에서 드래그 감각을 반복 측정하지는 않았다.
  - 실제 FFmpeg 실측은 10초 합성 비디오/1fps 한 조합의 미디어 레이어이며, 오디오는 같은 TS 불변식과 계약 테스트로만 확인했다. Rust `normalize_project()`의 방어적 freeze clamp 30은 무변경이며, TS가 전달하는 정규화 프로젝트는 이제 항상 0..10초와 `duration=sourceSpan/speed+freeze`를 만족한다.

### 실결함 수정: 키프레임 opacity의 FFmpeg sendcmd가 1프레임 앞당겨 적용되던 문제 (2026-12-31)

- **원인**:
  - `opacity_chain()`이 `sendcmd` 명령 시각을 `(frame - 1) / fps`로 기록했다. FFmpeg 7.1.5의 `sendcmd`는 타임스탬프가 현재 프레임 PTS 이하인 명령을 그 프레임에 적용하므로, 타깃 프레임 N의 opacity가 프레임 N-1에 먼저 적용됐다.
  - 프리뷰 `transformAt()`·`keyframe_value_at()`은 프레임 `f`에서 `f / fps`의 키프레임 값을 쓰지만, 내보내기는 한 프레임 앞선 값을 써서 0.5초 선형 0→1 구간에서 프레임 0이 opacity 0 대신 1/15, 프레임 14가 14/15 대신 1.0이 됐다.
- **수정**:
  - 각 샘플 프레임의 명령을 `(frame as f64 - 0.5) / fps`로 반프레임 앞에 배치했다. 프레임 0은 기존 `colorchannelmixer@...=aa=initial`로 유지되고, 프레임 N은 N-0.5 프레임 시각의 명령으로 정확히 N에 적용된다. 긴 클립의 stride 샘플링 상한은 유지했다.
  - Rust 회귀 테스트 `opacity_keyframes_apply_to_their_sampled_frame_not_the_next_one`: `build_render_plan()`이 쓴 `opacity-1.cmd`의 15개 명령 시각·값을 `keyframe_value_at(frame / fps)`와 대조한다.
  - 실제 FFmpeg 증거 테스트 `opacity_keyframe_ffmpeg_evidence`(ignored): `build_render_plan()` 그대로 640×360@30, 0.5초 linear opacity 0→1, 15프레임을 렌더해 중심 RGB를 프리뷰 기대값과 비교한다(8-bit YUV420 변환 여유 ±4).
- **수정 전/후 실측** (`opacity-keyframe-ffmpeg-{before,after}.{json,cmd,filter.txt}`, `opacity-keyframe-{rust,ffmpeg}-{before,after}.log`):
  - 수정 전: 프레임 1 명령이 `0.000000s`에 기록돼 프레임 0 RGB `(22,26,39)` vs 기대 `(7,11,26)`, 프레임 14 `(255,255,255)` vs 기대 `(238,239,240)` — **최대 채널 오차 17**. Rust 회귀 테스트도 `frame 1 command scheduled at 0.000000s, expected 0.016667s`로 실패.
  - 수정 후: 첫 명령 `0.016667s`, 프레임 0 `(6,10,25)` vs 기대 `(7,11,26)`, 프레임 14 `(236,238,238)` vs 기대 `(238,239,240)` — **최대 채널 오차 3**(YUV420 반올림), 허용치 ±4 통과. Rust 회귀 테스트 통과.
- **검증**:
  - `PATH=/opt/node22/bin:$PATH npm test` → **167 passed / 0 failed** (`opacity-keyframe-npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0 (`opacity-keyframe-tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과, `index-4UDzeMIG.js` **497.12 kB / gzip 157.52 kB** (`opacity-keyframe-build.log`).
  - `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-studio/cargo-target FULLMOON_STUDIO_SCRATCH=/mnt/ssd120/build/fullmoon-studio/test-tmp cargo test --offline -j 2 studio` → **31 passed / 0 failed / 15 ignored** (`opacity-keyframe-cargo-studio.log`).
  - `git diff --check` 통과. 이번 회차에는 Vite/Chromium을 띄우지 않았고 테스트용 FFmpeg 프로세스도 남지 않았다.
- **한계(정직)**:
  - 픽셀 실측은 640×360@30·0.5초·linear opacity 0→1 한 조합의 중심 픽셀이다. ease-in-out은 같은 `keyframe_value_at()`·`sendcmd` 경로를 타지만 별도 픽셀 렌더로 반복하지 않았다.
  - 60초를 넘는 클립의 의도적 stride 샘플링(최대 1800개 명령)은 그대로이며, 이번 수정은 각 샘플 명령의 프레임 정렬만 바로잡는다.
  - 통합 검증 중 공유 호스트 IO pressure가 높아 기존 `cancelled_render_kills_ffmpeg_and_removes_scratch_outputs`가 첫 실행에서 27.9초(제한 20초)로 1회 시간초과했다. 코드 무변경 상태에서 단독 재실행 8.97초·전체 studio 재실행 21.67초에 통과했다(`opacity-keyframe-cancel-rerun.log`).

### 실결함 수정: 오디오 자동 크로스페이드가 프리뷰·FFmpeg에서 무시되던 문제 (2026-12-31)

- **원인**:
  - `normalizeProject()`와 Rust `normalize_project()`는 오디오 트랙을 포함한 모든 트랙에 겹침 기반 `crossfade`를 계산하고, `StudioTimeline`도 오디오 클립에 크로스페이드 오버레이를 그렸다.
  - 그러나 프리뷰 `clipAudioGain()`은 명시적 `fadeIn`/`fadeOut`만 적용했고, Rust `build_audio_node()`도 `clip.fade_in`/`clip.fade_out`만 `afade`로 변환했다. 따라서 `autoCrossfade`가 켜진 겹치는 오디오 클립은 타임라인 표시와 달리 프리뷰·내보내기에서 양쪽 모두 풀 게인으로 합산됐다.
- **수정**:
  - `launcher/src/studio/model.ts`: `clipAudioGain()`이 시각 레이어와 동일한 `transitionAlpha(clip, siblings, localTime)` 엔벨로프를 곱하도록 통일했다. `audioMixAt()`은 각 활성 클립의 같은 트랙 `item.siblings`를 전달한다. 명시적 페이드, 자동 크로스페이드, 원클릭 전환의 `max`·클립 길이 클램프 의미는 기존 `clip_fades()`와 동일하다.
  - `launcher/src-tauri/src/studio.rs`: `build_audio_node()`가 소유 트랙의 `siblings`를 받아 `clip_fades(clip, siblings)`를 사용하고, 그 결과를 기존 `afade=t=in/out` 체인에 적용한다. 네 개 호출 지점 모두 `&track.clips`를 전달한다.
  - 크로스페이드와 무관한 더킹·노멀라이즈 계약 테스트 3건은 `autoCrossfade: false`로 격리해 기존 수학을 그대로 검증하게 했다.
  - 회귀 테스트: TS `E3: overlapping audio clips ramp the preview gain like the FFmpeg audio crossfade`, Rust `overlapping_audio_clips_use_preview_auto_crossfade`. 실제 FFmpeg 증거 테스트 `audio_crossfade_render_evidence`(ignored)는 2초 겹침·자동 크로스페이드 2초인 440/880Hz 오디오 클립 2개를 `build_render_plan_with_audio()` 그래프로 48kHz stereo 렌더하고, 단독 구간으로 보정한 뒤 겹침 구간의 두 톤 진폭을 코히런트 측정한다.
- **수정 전/후 실측** (`audio-crossfade-{before,after}.json`, `outputs/audio-crossfade-{before,after}.{wav,filter.txt}`, `audio-crossfade-ffmpeg-{before,after}.log`):
  - 수정 전: TS 회귀 테스트가 `fading-out audio clip should be at 75%`로 실패(실제 1.0), Rust 회귀 테스트가 `afade=` 0개 vs 기대 2개로 실패. 실제 FFmpeg 7.1.5 그래프도 `afadeCount=0`, `usesPreviewCrossfade=false`였고, 단독 구간 기준 진폭 0.176738 대비 겹침 2.1초에서 A 0.176737·B 0.176739(기대 0.167901·0.008837)로 **최대 진폭 오차 0.167902**(허용 0.012)였다.
  - 수정 후: 그래프에 `afade=t=out:st=2.0000:d=2.0000`(A)와 `afade=t=in:st=0:d=2.0000`(B)가 정확히 2개 들어갔고, 2.1초 A 0.167900·B 0.008837, 3.5초 A 0.044184·B 0.132554로 기대 램프와 일치했다. **최대 진폭 오차 5.344e-7**로 허용치 통과.
- **검증**:
  - `PATH=/opt/node22/bin:$PATH npm test` → **168 passed / 0 failed** (`audio-crossfade-npm-test.log`; 수정 전 실패 로그는 `audio-crossfade-npm-test-before.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트 (`audio-crossfade-tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과, `index-B4Pz3UIt.js` **497.02 kB / gzip 157.51 kB** (`audio-crossfade-build.log`).
  - `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-studio/cargo-target FULLMOON_STUDIO_SCRATCH=/mnt/ssd120/build/fullmoon-studio/test-tmp cargo test --offline -j 2 studio` → **32 passed / 0 failed / 16 ignored** (`audio-crossfade-cargo-studio.log`; 수정 전 단위 실패 로그는 `audio-crossfade-rust-unit-before.log`).
  - `git diff --check` 통과. 이번 회차에는 Vite/Chromium을 띄우지 않았고 테스트용 FFmpeg 프로세스도 종료됐다.
- **한계(정직)**:
  - FFmpeg 실측은 AAC 인코딩 전 `[aout]` WAV(48kHz stereo f32)와 `audio_only=true` 프로덕션 플래너 경로다. 합성 톤 합이 리미터 knee(0.88) 아래라 리미터 비선형 구간은 포함하지 않는다.
  - 2초 상한과 `max(명시적 fade, 겹침/전환)` 의미는 기존 프리뷰·영상 계약을 그대로 따랐으며, 2초를 넘는 겹침에서 페이드 창을 재설계하지는 않았다.

### 실결함 수정: 꼬리 프리즈만 남긴 클립이 FFmpeg에서 이동 영상·오디오로 내보내지던 문제 (2026-12-31)

- **원인**:
  - TS `trimClip()`은 10초 원본 + 2초 tail freeze 클립의 in-point를 마지막까지 당기면 `sourceStart=10`, `sourceSpan=0`, `freeze=2`, `duration=2`인 상태를 만든다(기존 계약 테스트 `E3: trimming the in-point into a tail freeze preserves the real source end`). 프리뷰 `PreviewMedia`/`PreviewAudio`는 `baseDuration = sourceSpan / speed = 0`이므로 클립 내내 `sourceStart`의 프레임을 유지하고 오디오를 일시정지한다.
  - 반면 Rust `effective_source_range()`는 `source_span <= 0.01`을 "source_span 미기록" 레거시 값으로 간주해 `remaining.min(30)`으로 바꿨다. 그래서 `sourceSpan=0`인 정상 프리즈 클립도 export에서는 `trim=start=0:duration=20.0000`과 `atrim=start=0:duration=20.0000`으로 계획되어, 프리뷰가 멈춘 프레임 대신 원본 영상과 오디오를 계속 재생했다.
  - 수정 전 실측(30초 `320x180@30` 색상 사이클 + 440Hz 원본, `sourceStart=10/sourceSpan=0/freeze=2` 2초 클립): 0.5초와 1.5초 프레임 중심 RGB가 `[0,175,0]`(초록)에서 `[36,45,254]`(파랑)로 바뀌어 `meanAbsRgbDiff=139.993`(프리뷰 기대 `0.0`), 오디오 `max_volume=-8.5 dB`(프리뷰 기대 무음)였다.
- **수정(Rust `studio.rs`)**:
  - `effective_source_range()`: 편집기 정규화 불변식 `duration = source_span / speed + freeze`를 이용해 `source_span≈0 && freeze>0 && duration<=freeze+0.06`을 명시적 전체 프리즈 홀드로 판별한다. 양수 `source_span`은 0.01초 미만이어도 그대로 사용하고, `freeze`가 없는 0만 레거시 `remaining.min(30)` 폴백으로 남겼다.
  - `build_media_layer()`: 전체 프리즈 클립은 `trim=end_frame=1,tpad=stop_mode=clone:stop_duration={duration},fps={fps}`로 `sourceStart`의 한 프레임을 클립 길이만큼 복제한다. `setpts`를 `tpad` 앞에 두면 duration 0 프레임이 되어 clone이 비므로 `tpad` 뒤의 공통 `setpts=PTS-STARTPTS`에 맡긴다.
  - `build_audio_node()`: `source_span≈0`이면 원본 오디오를 읽지 않고 `anullsrc=r=48000:cl=stereo,atrim=duration={duration}`으로 무음을 만든다. `AudioMixEntry`/ducking 윈도우 등록은 그대로 유지해 프리뷰 `audioMixAt()`의 활성 클립 계약과 맞췄다.
  - 회귀 테스트: Rust `fully_frozen_head_trim_exports_held_frame_and_silence`, `tiny_positive_source_span_and_legacy_zero_are_distinguished`; 실제 FFmpeg 증거 테스트 `freeze_hold_render_evidence`(ignored).
- **수정 전/후 실측** (`freeze-hold-{before,after}.json`, `outputs/freeze-hold-{before,after}.{mp4,filter.txt,cmd}`, `outputs/freeze-hold-{before,after}-{0.5,1.5}s.png`, `freeze-hold-source.mp4`):
  - `build_render_plan()`의 실제 export 그래프를 `-ss 10.0000` 입력으로 libx264/AAC 렌더해 0.5초·1.5초 프레임과 오디오 피크를 측정했다. 프리뷰가 붙드는 소스 10.0초 프레임은 `[0,177,0]`이다.
  - 수정 전: `graph.freezesFirstFrame=false`, `graph.audioSilenceSource=false`, 중심 RGB `[0,175,0]`→`[36,45,254]`, `meanAbsRgbDiff=139.993`, `audioMaxDb=-8.5`, `pass=false`.
  - 수정 후: 그래프에 `trim=end_frame=1,tpad=stop_mode=clone:stop_duration=2.0000`과 `anullsrc`가 들어갔고, 0.5초·1.5초 중심 RGB 모두 `[0,175,0]`, `meanAbsRgbDiff=0.0`, `audioMaxDb=-91.0`(FFmpeg digital-silence floor), `pass=true`.
- **검증**:
  - 수정 전 단위 테스트: 두 신규 Rust 테스트가 `duration=20.0000`/`26.0000` 폴백과 `trim=end_frame=1` 부재로 실패(`freeze-hold-rust-unit-before.log`). 수정 후 통과(`freeze-hold-rust-unit-after.log`).
  - 실제 FFmpeg 증거: 수정 전 `freeze-hold-ffmpeg-before.log`는 기대 위반으로 assert 실패(JSON·MP4 선저장), 수정 후 `freeze-hold-ffmpeg-after.log` 통과.
  - `PATH=/opt/node22/bin:$PATH npm test` → **168 passed / 0 failed** (`freeze-hold-npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트 (`freeze-hold-tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과, `index-B4Pz3UIt.js` 497.02 kB / gzip 157.51 kB (`freeze-hold-build.log`).
  - `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-studio/cargo-target FULLMOON_STUDIO_SCRATCH=/mnt/ssd120/build/fullmoon-studio/test-tmp cargo test --offline -j 2 studio` → **34 passed / 0 failed / 17 ignored** (`freeze-hold-cargo-studio.log`).
  - `git diff --check` 통과. 이번 레인에서 띄운 Vite/Chromium/FFmpeg 잔여 프로세스 0개(타 레인 `:5921` 프로세스는 건드리지 않음).
- **한계(정직)**:
  - 이번 실측은 `build_render_plan()`이 만든 FFmpeg export 그래프를 직접 렌더한 것으로, Tauri 앱에서 마우스로 트림하는 E2E는 기존 TS `trimClip` 계약 테스트로 상태를 재현했다.
  - 프리뷰 정지는 `sourceStart` 프레임 유지 계약이며, 컨테이너 keyframe 탐색에 따른 ±1프레임 차이는 이번 수정 범위 밖이다.

### 실결함 수정: 클립 스플릿이 페이드·전환 엔벨로프를 복제해 컷 지점에 딥을 만들던 문제 (2026-12-31)

- **원인**:
  - `splitClipAt()`은 오른쪽 조각에 원본 클립을 그대로 복제한 뒤 `fadeOut`만 `duration/2`로 줄이고, 왼쪽에도 `fadeOut`을 남긴 채 `duration/2`로 줄였다. `fadeIn`과 원클릭 `transition`은 양쪽 모두에 복제됐다.
  - 페이드/전환은 클립의 바깥 경계에 고정된 엔벨로프인데(시작의 `fadeIn`, 끝의 `fadeOut`·`transition`), 스플릿이 이를 안쪽 컷에까지 복사했다. 그래서 5초 클립(`fadeIn=1`, `fadeOut=0.5`, `transition=fade`, `transitionDuration=1`)을 2.5초에서 자르면 프리뷰 `transitionAlpha()`가 컷에서 `1 → 0`으로 떨어졌고, 같은 `clip_fades()`를 쓰는 FFmpeg 내보내기도 컷에 검은 프레임과 오디오 딥을 만들었다. 스플릿은 순수 절단이어야 하므로 편집 정밀도 결함이다.
- **수정(TS 모델 + Rust 증거 테스트만, 프로덕션 Rust 무변경)**:
  - `launcher/src/studio/model.ts` `splitClipAt()`: 오른쪽은 시작 경계가 새로 생기므로 `right.fadeIn = 0`으로 두고, 원래 끝 경계에 속하는 `fadeOut`·`transition`·`transitionDuration`은 오른쪽에 유지한다. 왼쪽은 원래 시작 경계의 `fadeIn`만 유지하고 `clip.fadeOut = 0`, `clip.transition = "none"`으로 컷에 새 페이드/전환이 생기지 않게 했다. `duration/2`로 페이드를 임의 축소하던 클램프도 제거했다(렌더 시 `duration` 클램프는 기존 그대로).
  - `launcher/scripts/studio-contract.test.ts`: 회귀 테스트 `E3: split keeps fades on the original clip edges and preserves the seam envelope` 추가. 스플릿 전후 `transitionAlpha()`를 0·0.5·1·1.5·2.4·2.5·2.6·3.5·4·4.5·4.9초에서 대조하고, 경계 소유권(`left.fadeIn`, `right.fadeOut`/`transition`)과 `clipAudioGain()`의 컷 게인까지 단언한다.
  - `launcher/src-tauri/src/studio.rs`: ignored 증거 테스트 `split_fade_render_evidence` 추가. TS 모델이 만든 `split-fade-{before,after}.project.json`을 그대로 읽어 `build_render_plan()`으로 실제 libx264/AAC MP4를 렌더하고, 스플릿 전 참조 클립 렌더와 프레임 RGB·오디오 피크를 비교한다.
- **수정 전/후 실측** (`split-fade-probe.mjs`, `split-fade-{before,after}.preview.json`, `split-fade-{before,after}.ffmpeg.json`, `split-fade-rust-{before,after}.log`, `outputs/split-fade-*`):
  - 환경: FFmpeg 7.1.5, `build_render_plan()` 전체 export 그래프, 320×180@30, 7초 타임라인, 6초 흰색 영상 + 440Hz 사인(리미터 니 이하) 원본, `fadeIn=1`, `fadeOut=0.5`, `transition=fade`, `transitionDuration=1`, 2.5초에서 스플릿.
  - 프리뷰 모델: 수정 전 `seamAlphaBefore=1`, `seamAlphaAfter=0`(`envelopeMatch=false`); 수정 후 `1 → 1`(`envelopeMatch=true`). 2.4초 알파도 수정 전 `1 → 0.1`에서 수정 후 `1`로 복원됐다.
  - 실제 FFmpeg 수정 전: 컷 직전 2.4초 중심 RGB `[255,255,255] → [31,35,48]`(`meanAbsRgbDiff=217.00`), 2.5초 `[255,255,255] → [6,10,25]`(`241.33`), 2.6초 `[255,255,255] → [29,33,46]`(`219.00`). 오디오 피크는 참조 `-21.1 dB` 대비 2.4/2.6초 `-37.6 dB`(16.5 dB 하락), 2.5초 `-47.2 dB`(26.1 dB 하락). 그래프에는 왼쪽 `fade=t=out:st=1.5000:d=1.0000`과 오른쪽 `fade=t=in:st=2.5000:d=1.0000`이 들어갔다. `pass=false`(최대 RGB 평균차 241.333, 최대 채널차 249, 최대 오디오차 26.10 dB).
  - 실제 FFmpeg 수정 후: 10개 샘플 전부 프레임 RGB·오디오 피크가 참조 렌더와 **정확히 일치**(`maxMeanAbsRgbDiff=0.0`, `maxChannelDiff=0`, `maxAudioDiffDb=0.0`, `pass=true`). 그래프의 왼쪽은 `fade=t=in:st=0.0000:d=1.0000`만, 오른쪽은 `fade=t=out:st=4.0000:d=1.0000`만 갖는다.
- **검증**:
  - 수정 전 `npm test`: 신규 회귀 테스트 1건 실패(`split changed the fade envelope at 2.4s: 1 -> 0.10000000000000009`, `split-fade-npm-test-before.log`). 수정 후 **169 passed / 0 failed**(`split-fade-npm-test-after.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`split-fade-tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과, `index-Du2qiEpX.js` 496.99 kB / gzip 157.50 kB(`split-fade-build.log`).
  - `CARGO_TARGET_DIR=/mnt/ssd120/build/fullmoon-studio/cargo-target FULLMOON_STUDIO_SCRATCH=/mnt/ssd120/build/fullmoon-studio/test-tmp cargo test --offline -j 2 studio` → **34 passed / 0 failed / 18 ignored**(`split-fade-cargo-studio.log`).
  - `git diff --check` 통과. 본 레인에서 띄운 Vite/Chromium/FFmpeg 잔여 프로세스 0개(타 레인 `:5921`은 건드리지 않음).
- **한계(정직)**:
  - 페이드가 걸린 구간 한가운데를 자르는 경우(예: 2초 페이드아웃 중간에서 스플릿), 현재 클립 스키마는 클립 끝 기준 길이만 표현할 수 있어 원래의 부분 알파를 정확히 재현할 수 없다. 이번 수정은 컷에 새 페이드를 만들지 않고 바깥 경계 페이드를 원래 조각에 남기는 계약이며, 실측은 페이드가 컷과 겹치지 않는 2.5초 컷으로 검증했다.
  - FFmpeg 실측은 `build_render_plan()`을 직접 렌더한 것이고 Tauri UI에서 마우스로 스플릿하는 E2E는 아니다. `split_fade_render_evidence`는 `split-fade-probe.mjs`가 만든 증거 디렉터리의 프로젝트 JSON을 입력으로 사용한다.

### 실결함 수정: 노멀라이즈/더킹 AAC 트림 캐시가 전환·자동 크로스페이드 엔벨로프를 무시하던 문제 (2026-12-31)

- **원인**:
  - 직전 오디오 크로스페이드 수정(`d665b2f`)에서 `clipAudioGain()`이 명시적 페이드뿐 아니라 `transitionAlpha()`의 원클릭 전환(`transition`/`transitionDuration`)과 겹침 자동 크로스페이드(`autoCrossfade`→`crossfade`)까지 노멀라이즈·더킹 전 신호 엔벨로프에 적용하게 됐다.
  - 그러나 프리뷰 AAC 납품 트림 캐시 키인 `previewAudioSignature()`는 기존 `fadeIn`/`fadeOut`만 해시하고 `project.autoCrossfade`, `clip.transition`, `clip.transitionDuration`, `clip.crossfade`를 빠뜨렸다. 전환/크로스페이드를 바꾸면 실제 믹스와 `studio_preview_trim` FFmpeg 프로브 결과가 달라지는데도 캐시가 적중해, 프리뷰는 이전 트림을 계속 적용하고 내보내기는 새 트림을 적용했다.
  - 실제 FFmpeg 7.1.5 `preview_trim_core` 실측에서 노멀라이즈된 16kHz 톤 2클립의 트림은 전환 none **0.850242**→fade **0.922086**(Δ**0.7046 dB**), 노멀라이즈+더킹 베드/보이스 자동 크로스페이드 off **0.860540**→on **0.932763**(Δ**0.7000 dB**)로 바뀐다. 즉 수정 전에는 두 경우 모두 서명이 동일해 프리뷰가 납품 믹스보다 약 **0.70 dB** 낮게 재생될 수 있었다.
- **수정(TS 모델 한정, 프로덕션 Rust 무변경)**:
  - `launcher/src/studio/model.ts` `previewAudioSignature()`에 `project.autoCrossfade`, `clip.transition`, `clip.transitionDuration`, `clip.crossfade`를 추가했다. 이제 `clipAudioGain()`의 입력이 바뀌면 `previewTrimCache`가 미스되어 `core.studio_preview_trim`이 새 FFmpeg AAC 트림을 재측정하고 `StudioPreview`의 마스터 trim GainNode가 내보내기와 같은 값을 적용한다.
- **회귀 테스트·실측**:
  - `launcher/scripts/studio-contract.test.ts`: `E3: normalized/ducked AAC trim cache invalidates on fade-envelope edits` 추가. 노멀라이즈+더킹 베드/보이스 픽스처에서 `transition`, `transitionDuration`, `autoCrossfade` 변경 시 `previewAudioSignature()`가 달라져야 함을 단언한다.
  - `launcher/src-tauri/src/studio.rs`: ignored 증거 테스트 `audio_trim_envelope_evidence` 추가. 실제 `tone16k-4s.wav`로 전환 none/fade, 더킹 자동 크로스페이드 off/on 4케이스를 `preview_trim_core`와 `render_core`로 각각 FFmpeg 7.1.5 AAC 160k/H.264 렌더하고, 프리뷰 트림=내보내기 트림·AAC/ffprobe·true peak·필터 그래프(`volume=0.2800:enable='...'`, `afade=t=out`)를 기록한다.
  - 수정 전: 새 TS 테스트 실패(`one-click transition must invalidate the normalized/ducking AAC trim probe`, 169 passed / 1 failed, `audio-trim-envelope-npm-test-before.log`), `audio-trim-envelope-before.probe.json`은 `signatureChanged={transition:false, transitionDuration:false, autoCrossfade:false}`, `pass=false`; 같은 시점 FFmpeg 실측은 위 두 쌍의 트림 차이 Δ0.7046/0.7000 dB를 기록(`audio-trim-envelope-before.ffmpeg.json`).
  - 수정 후: `npm test` **170 passed / 0 failed**(`audio-trim-envelope-npm-test-after.log`), `audio-trim-envelope-after.probe.json`은 `signatureChanged` 3개 모두 `true`·`pass=true`; 실제 FFmpeg 7.1.5 4케이스 렌더의 preview/export 트림 일치(`trimsMatch=true`), true peak **-0.8 / -0.6 / -0.3 / -0.6 dBFS**, ffprobe AAC 비트레이트 **159701 / 142981 / 159377 / 158930 bps**, 길이 **8 / 8 / 6 / 6 s** (`audio-trim-envelope-after.ffmpeg.json`, `outputs/audio-trim-envelope-after-*.mp4`, `.filter.txt`).
- **검증**:
  - `PATH=/opt/node22/bin:$PATH npm test` → **170 passed / 0 failed**.
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`audio-trim-envelope-tsc.log`).
  - `npm run build` → 통과, `index-0rjuNRWQ.js` **497.08 kB / gzip 157.51 kB**(`audio-trim-envelope-build.log`).
  - `cargo test --offline -j 2 studio` → **34 passed / 0 failed / 19 ignored**(`audio-trim-envelope-cargo-studio.log`).
  - ignored 실렌더 `audio_trim_envelope_evidence` before/after 각각 **1 passed**(`audio-trim-envelope-rust-before.log`, `audio-trim-envelope-rust-after.log`).
  - `git diff --check` 통과. 본 레인에서 띄운 Vite/Chromium/FFmpeg 잔여 프로세스 0개(타 레인·`release/client-1231-rc` 무접촉).
- **한계(정직)**:
  - 이번 실측은 TS `previewAudioSignature()`/model 계약과 Rust `preview_trim_core`·`render_core` FFmpeg 7.1.5 렌더를 결합한 것이며, Tauri 풀 셸에서 전환 슬라이더를 조작한 뒤 IPC `studio_preview_trim` 왕복을 브라우저 E2E로 재측정하지는 않았다.
  - `previewAudioSignature()`는 여전히 에셋별 정적 메타데이터(`channels`/`hasAudio`)와 peak 캐시 값 자체를 해시하지 않는다. 같은 asset id로 소스 파일이 교체되지 않는다는 현재 import 계약에서는 정적이지만, 향후 미디어 교체 기능을 추가하면 함께 키에 넣어야 한다.

### 실결함 수정: uncapped HEVC/AV1 내보내기가 프리셋 비트레이트 상한을 무시하던 문제 (2026-12-31)

- **원인**:
  - `EXPORT_PRESETS`의 YouTube 1080p60(12,000 kbps), YouTube 4K60(40,000 kbps), Shorts 9:16(10,000 kbps) 요청은 `StudioRenderRequest.bitrateKbps`로 Rust `codec_args()`에 전달된다. H.264 uncapped 경로는 `-crf 20 -maxrate {rate}k -bufsize {2*rate}k`로 프리셋 상한을 걸지만, `libx265` uncapped 경로는 `-crf 24`만, `libaom-av1` uncapped 경로는 `-crf 30 -b:v 0`만 받아 **HEVC/AV1을 고르면 비트레이트 상한이 완전히 무시됐다.**
  - 고엔트로피 `testsrc2+noise` 1280×720@30 2초 픽스처를 프로덕션 `render_core`로 렌더하고 `bitrateKbps=1,000`을 요청한 수정 전 실측: HEVC **4,028,928 bps** (`1,013,831 B`), AV1 **2,742,620 bps** (`689,370 B`)로 둘 다 2× VBV 허용치(2,000,000 bps)를 초과했다. 수정 전 Rust 단위 테스트도 `-maxrate`/`-bufsize` 부재로 실패했다.
- **수정(Rust `launcher/src-tauri/src/studio.rs`)**:
  - `codec_args()` `libx265` uncapped: `-crf 24`를 유지하면서 `-maxrate {rate}k -bufsize {2*rate}k`를 추가해 HEVC CRF+VBV 상한을 적용했다.
  - `codec_args()` `libaom-av1` uncapped: libaom은 `-b:v 0`과 `-maxrate`를 함께 주면 `Rate control parameters set without a bitrate`로 실패하므로, `-crf 30 -b:v {rate}k -maxrate {rate}k -bufsize {2*rate}k` 제약 품질(constrained quality) 모드로 바꿔 CRF 품질을 유지하면서 프리셋 비트레이트를 지키게 했다.
  - H.264 및 capped 경로는 변경하지 않았다. TS 프리셋 모델·UI는 이미 `bitrateKbps`를 전달하고 있어 TS 변경이 필요 없었다.
  - 회귀 테스트: `ffmpeg_args_probe_helpers_and_two_pass_codec_flags`에 HEVC/AV1 uncapped `-maxrate`/`-bufsize` 단언 추가, ignored 실렌더 `uncapped_codec_bitrate_ceiling_evidence` 추가.
- **수정 전/후 실측** (`export-presets/outputs/codec-bitrate-ceiling-{before,after}.json`, `export-codec-ceiling-*`, `pre-fix-*.log`, `post-fix-*.log`):
  - 수정 전: `pass=false`; HEVC **4,028,928 bps**, AV1 **2,742,620 bps** (요청 1,000 kbps, 임계 2,000,000 bps). 당시 단위 테스트 실패.
  - 수정 후: `pass=true`; HEVC **1,229,272 bps**(`314,032 B`), AV1 **678,428 bps**(`173,322 B`)로 각각 상한 이내. 단위 테스트 통과.
- **프리셋 4종 실제 FFmpeg 7.1.5 · ffprobe 실측** (`export-presets/export-presets-summary.json`):
  - YouTube 1080p60: **1920×1080@60**, H.264 High L4.2, yuv420p, video **3,354,496 bps**, 1.5s, **661,475 B**.
  - YouTube 4K60: **3840×2160@60**, H.264 High L5.2, yuv420p, video **8,624,544 bps**, 0.75s, **826,409 B**.
  - Shorts/Reels 9:16: **1080×1920@60**, DAR **9:16**, H.264 High L4.2, 배경 블러 `boxblur=24:2` 확인, video **1,952,389 bps**, 1.5s, **398,580 B**.
  - Discord 8MB: **1280×720@30**, libx264 2-pass, **7,490,907 B (<8,000,000 B)**, 12.0s; Discord 25MB: **1920×1080@30**, libx264 2-pass, **23,385,052 B (<25,000,000 B)**, 12.0s. 두 케이스 모두 상한이 실제로 걸리도록 30,000 kbps 프로브를 사용했고(UI 모델은 4,000/10,000 kbps로 상한 예산보다 낮음), `run_evidence_render`가 크기 상한을 실측 검증했다.
  - 코덱 분기: HEVC **`hvc1`**/Main/`libx265`, AV1 **`av01`**/Main/`libaom-av1`; 모든 케이스 AAC LC 48kHz stereo, 해상도·`r_frame_rate`·`avg_frame_rate`·DAR을 ffprobe로 일치 확인.
- **검증**:
  - `PATH=/opt/node22/bin:$PATH npm test` → **170 passed / 0 failed** (`export-presets/npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트 (`export-presets/tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과(`index-0rjuNRWQ.js` 497.08 kB / gzip 157.51 kB, `export-presets/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **34 passed / 0 failed / 20 ignored** (`export-presets/cargo-test-studio.log`).
  - ignored 실렌더: `uncapped_codec_bitrate_ceiling_evidence` 수정 전 **1 failed** / 수정 후 **1 passed**; `real_export_presets_and_codecs_evidence` **1 passed** (132.85s, `export-presets-ffmpeg.log`).
  - `git diff --check` 통과. 테스트용 Vite/Chromium/FFmpeg 잔여 프로세스 없음. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉.
- **한계(정직)**:
  - 비트레이트 회귀 실측은 2초 720p30 고엔트로피 픽스처에서 1,000 kbps 경계를 분리 검증한 것이다. 프리셋 4종 실측은 짧은 `testsrc2` 픽스처(12초 Discord 포함) 기준이므로 장편 실사 소재의 VBV 수렴·품질은 별도 측정이 필요하다.
  - 2초 VBV 버퍼는 클립 시작에서 1초분 버스트를 허용하므로 회귀 임계는 요청의 2배로 두었다. HEVC/AV1 하드웨어 인코더(NVENC/QSV/AMF/VideoToolbox/VA-API) 경로는 이번 소프트웨어 실측 범위 밖이다.

### 실결함 수정: 좁게 계산된 자막 폭 예산으로 긴 숫자·기호·굵은 자막이 프레임/세이프에어리어 밖으로 잘리던 문제 (2026-12-31)

- **원인**:
  - `wrapCaptionText()`와 Rust `wrap_caption_text()`가 공유하는 문자 폭 모델이 `'1'`·`'J'`를 좁은 글자(0.34em)로, `~ + = < > $ ^ \``와 일부 기호를 0.48em로 계산했다. 번들 Pretendard(Regular/SemiBold/ExtraBold; CSS `font-weight: 700`은 800 ExtraBold로 매칭)와 FFmpeg 폴백 Noto Sans CJK의 실제 advance는 `'1'` 0.521em, `'J'` 0.558em, `'~'` 0.662em, `'W'` 1.027em, `'%'` 0.992em, `'가'` 0.920em이다.
  - 42px 자막은 `0.82*1920 - 0.48*42 = 1554.24px`의 텍스트 예산 안에 들어가야 하는데, 모델이 108자리 숫자를 한 줄(37.005em)로 허용해 Noto 렌더 폭이 108×0.521×42 = 2363px가 되었다. 결과적으로 1920px 프레임 양끝이 잘리고 5% 세이프에어리어를 벗어났으며, 굵은 자막의 `W`/`%`/대문자/숫자도 ExtraBold 실측보다 좁게 계산됐다.
  - 수정 전 1920×1080 실렌더(굵은 42px `"주문번호 " + "1"×120`): 줄바꿈 2줄, 흰 글자 bbox `[7,504,1919,582]`로 오른쪽 프레임 경계(1919)에 닿아 잘림, `edgesTouched=true`, `insideFivePercentSafeArea=false`, `pass=false`.
- **수정(TS `model.ts` + Rust `studio.rs`, 동일 폭 표)**:
  - 폭 버킷을 번들 Pretendard 3개 웨이트와 Noto Sans CJK 실측 최댓값 이상으로 재책정했다: `W`/`%` 1.060em, `M m w @ # &` 0.920em, `A-Z` 0.800em, `a-z`/`0-9` 0.720em, 좁은 글자(`i I l j t f r | . , : ; ' !`) 0.440em, 기타 ASCII 0.700em. CJK 1.040em과 이모지 클러스터 1.200em은 유지했다.
  - `'1'`과 `'J'`를 좁은 버킷에서 제거해 각각 숫자/대문자 버킷으로 보냈다. 두 언어의 줄바꿈 결과는 여전히 동일하며, 기존 한글/혼합 자막 계약 문자열(42px 한글 80자, 48px 혼합 문장)은 바뀌지 않았다.
  - 회귀 테스트: TS `E3: wide digit, symbol and bold caption lines stay inside the 82% safe-area budget`, Rust `caption_width_model_keeps_measured_wide_glyphs_inside_the_line_budget`. 실제 FFmpeg 증거 테스트 `caption_safe_area_render_evidence`(ignored) 추가.
- **수정 전/후 실측** (`/mnt/ssd120/evidence/fullmoon-studio/caption-safe-area/{pre-fix,post-fix}/outputs/`, `pre-fix-*.log`, `post-fix-*.log`):
  - 수정 전: TS/Rust 신규 회귀 테스트 실패(108/12자 vs 51/51/18자), 실렌더 `pass=false`, bbox `[7,504,1919,582]`, 2줄, `edgesTouched=true` (`pre-fix-ffmpeg.log`, `pre-fix-npm-test.log`, `pre-fix-rust-unit.log`).
  - 수정 후: 동일 1920×1080@30 H.264/yuv420p 2.0s 렌더(`ffprobe`: `h264`, `1920×1080`, `30/1`, `yuv420p`, `bit_rate 71,104`)에서 3줄, bbox `[388,475,1530,607]`(정규화 x 0.202–0.797, y 0.440–0.563), `edgesTouched=false`, `insideFivePercentSafeArea=true`, `pass=true`. 렌더 textfile은 공유 wrap 결과와 byte-for-byte 일치.
- **검증**:
  - `PATH=/opt/node22/bin:$PATH npm test` → **171 passed / 0 failed** (`post-fix-npm-test.log`; 수정 전 170 passed / 1 failed: `pre-fix-npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트 (`post-fix-tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과(`index-D5swCzU-.js` 497.09 kB / gzip 157.52 kB, `post-fix-build.log`).
  - `cargo test --offline -j 2 studio` → **35 passed / 0 failed / 21 ignored** (`post-fix-cargo-studio.log`).
  - ignored 실렌더: `caption_safe_area_render_evidence` 수정 전 **1 failed** / 수정 후 **1 passed** (`pre-fix-ffmpeg.log`, `post-fix-ffmpeg.log`). `git diff --check` 통과.
  - 테스트용 Vite/Chromium/FFmpeg 잔여 프로세스 없음. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉.
- **한계(정직)**:
  - 폭 표는 이 호스트에 설치된 번들 Pretendard Regular/SemiBold/ExtraBold와 Noto Sans CJK KR VF, 1920×1080 42px 자막에서 실측한 advance를 기준으로 했다. 다른 폰트 폴백(컬러 이모지 폰트, 사용자 지정 `FULLMOON_STUDIO_FONT`)은 실측 범위 밖이며, 이모지 클러스터 폭 1.2em은 종전 값을 유지했다.
  - 실렌더 증거는 단일 자막 클립·0.5초 프레임 샘플 기준이다. 텍스트의 줄바꿈과 5% 세이프에어리어, 배경 박스 패딩을 포함한 폭 예산은 검증했지만 9:16 세로 캔버스는 별도 실렌더하지 않았다.

### 실결함 수정: 다중 세그먼트 트림·스피드·크로스페이드 A/V 싱크 드리프트 (2026-12-31)

- **원인**:
  - FFmpeg 입력 `-ss`의 accurate seek는 비디오의 첫 출력 프레임을 `ceil(source_start * fps)` 프레임 경계로 올리지만, 오디오는 요청한 `source_start` 시각부터 읽는다. 프레임 경계에 맞지 않는 클립 시작(예: 30fps에서 `0.37s`→`0.4s`)은 비디오 대비 오디오가 최대 1프레임(**29.94ms**) 먼저 시작했다.
  - `atempo`(WSOLA)는 48kHz에서 2048-sample 창의 절반인 1024 samples(**21.33ms**)를 초기 latency로 소비한다. 스피드 클립의 오디오가 트림 인점보다 먼저 재생되어, 비프 마커 기준 **최대 29.94ms**의 A/V 차이를 만들었다.
- **수정(`launcher/src-tauri/src/studio.rs`, 프로덕션 그래프 및 FFmpeg 입력 경로만 변경)**:
  - `resolve_project_media()`의 ffprobe 결과에서 `ResolvedMedia.fps`를 보존하고, `render_clip_timing()`/`clip_source_timing()`으로 미디어 클립의 비디오 인점을 프레임 그리드(`ceil`)에 정렬했다. 컨테이너 timebase 반올림으로 다음 프레임을 건너뛰지 않도록 `-0.0001s` guard를 두고 asset 끝을 넘지 않게 제한하며, 입력 `-ss` 출력 정밀도를 `:.4`에서 `:.6`으로 올렸다.
  - `atempo_stages()`와 `atempo_prime_sec()`을 분리하고, 스피드 클립의 오디오는 `atrim=start=0:duration=...`, `aresample=48000`, `adelay=<atempo_prime>:all=1`, `atempo=...` 순서로 **무음 priming**을 넣었다. 트림 이전 소스를 읽지 않으면서 WSOLA 초기 소비를 흡수해 비디오 프레임과 같은 소스 시각에서 속도 변환이 시작된다. speed 1.0 경로는 기존과 동일한 직결 trim을 유지한다.
  - 프리뷰 트림/최종 내보내기가 공유하는 `build_render_plan_with_audio()`의 미디어·오디오 트랙 입력과 `build_audio_node()`/`build_media_layer()`가 모두 같은 `ClipSourceTiming`을 사용하도록 통일했다.
  - 회귀 테스트: non-ignored `speed_clip_graph_aligns_video_in_point_and_primes_audio`(그래프 계약 + 0초 클립 무음 priming)와 실제 FFmpeg/ffprobe 테스트 `multisegment_trim_speed_crossfade_keeps_av_in_sync`를 추가했다.
- **실측 비교** (`/mnt/ssd120/evidence/fullmoon-studio/multisegment-av-sync/`):
  - 640×360@30 H.264/AAC 12초 합성 fixture, 4개 세그먼트(트림 `0.37/4.13/6.61/9.17s`, span `2.20/2.55/1.92/1.875s`, speed `1.0/1.5/0.8/1.25`, 3번째 freeze `0.2s`), `autoCrossfade=true`, 880Hz 비프 + 화이트 플래시 마커를 디코딩해 14개 기대 마커를 측정했다.
  - 수정 전(`pre-fix/`, `pre-fix-test.log`): `expectedMarkers=14`, `missing=0`, `maxAudioError=0.02994s`, `maxAvDelta=0.02994s`, `maxFlashError=0.01667s`, `pass=false` — 회귀 테스트 **FAILED**.
  - 수정 후(`post-fix/`, `post-fix-test.log`): 동일 조건에서 `expectedMarkers=14`, `missing=0`, `maxAudioError=0.01044s`, `maxAvDelta=0.01723s`, `maxFlashError=0.01667s`, `pass=true` — 회귀 테스트 **PASS**. ffprobe에서 비디오 `h264` 640×360@30, 오디오 `aac`를 확인했다(`post-fix/ffprobe.json`, `pre-fix/ffprobe.json`).
  - 필터 그래프와 실제 렌더 산출물: `pre-fix/filter.txt`(수정 전 `atrim→atempo` 직결, `-ss 0.37` 등)와 `post-fix/filter.txt`(프레임 정렬 `-ss 0.399900`, `aresample=48000,adelay=21.3333:all=1,atempo`), 각 `render.mp4`·`summary.json`·`render-result.json`.
- **검증**:
  - `cargo test --offline -j 2 studio` → **37 passed / 0 failed / 21 ignored**(`cargo-test-studio.log`; 신규 회귀 2건 통과 포함).
  - `PATH=/opt/node22/bin:$PATH npm test` → **171 passed / 0 failed**(`npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과(`index-D5swCzU-.js` 497.09 kB / gzip 157.52 kB, `npm-build.log`).
  - `git diff --check` 통과. 테스트용 Vite/Chromium/FFmpeg/ffprobe 잔여 프로세스 없음. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉.
- **한계(정직)**:
  - 실측은 640×360@30 H.264/AAC 12초 합성 소재의 4세그먼트 수동 트림·speed `0.8/1.0/1.25/1.5`·freeze 조합이며, UI 드래그 E2E나 실사 소재 전체 구간 검증은 아니다.
  - 비디오 인점을 다음 프레임(`ceil`)으로 정렬하므로 비정렬 트림에서는 기존 비디오 출력과 동일하게 최대 1프레임 trim phase가 이동할 수 있다. 이번 수정은 그 프레임에 오디오를 맞추는 방향이며, WSOLA 잔여 오차는 실측 최대 **10.44ms**(오디오) / **17.23ms**(A/V) 수준이다(허용 임계 15ms/25ms).
  - 극단 speed `0.25/4.0`의 다단 `atempo` priming은 단위 테스트로만 확인했고 실제 FFmpeg 디코드 실측은 하지 않았다.

### 실결함 수정: 연속 분할 오디오 세그먼트의 정수 ms 지연 반올림으로 인한 팝·구간 중첩/공백 (2026-12-31)

- **원인**:
  - `build_audio_node()`가 클립의 타임라인 시작 지연을 `(clip.start * 1000.0).round()`로 계산해 `adelay=<정수 ms>:all=1`에 넣었다. 48 kHz 파이프라인에서 1 ms는 48 samples이므로, ms 정수가 아닌 시작점은 최대 **24 samples(0.5 ms)**까지 반올림됐다.
  - 연속 분할된 클립이 `0.5005s / 1.0010s / 1.5015s` 같은 비정수 ms 시작점을 가지면 `adelay`가 `500 / 1001 / 1502 ms`로 바뀐다. 앞 세그먼트의 실제 끝과 다음 세그먼트의 실제 시작이 어긋나 첫 seam에서는 **24 samples 겹쳐 톤 피크가 약 +6 dB** 튀고, 뒤 두 seam에서는 **24 samples 무음 구멍**이 생겼다.
  - 수정 전 그래프(`pre-fix/split.filter.txt`)의 실제 지연은 `adelay=500:all=1`, `adelay=1001:all=1`, `adelay=1502:all=1`이었고, 수정 전 실제 FFmpeg 7.1.5 렌더(`pre-fix/split.mp4`)를 디코딩하면 2000 Hz 톤의 seam 피크가 참조 `-10.46 dB`에서 `-4.53 dB`로 상승했다.
- **수정(`launcher/src-tauri/src/studio.rs`만 변경, Rust 프로덕션 그래프 + 테스트)**:
  - `audio_delay_samples_arg(seconds)`를 추가해 타임라인 시작을 48 kHz 샘플 그리드로 반올림하고 `adelay=<samples>S:all=1` 형식으로 출력한다. FFmpeg의 `S` 접미사는 지연을 ms가 아닌 samples 단위로 해석하므로 `0.5005s → 24024S`, `1.0010s → 48048S`, `1.5015s → 72072S`가 정확히 들어간다.
  - `build_audio_node()`의 최종 클립 배치 지연만 샘플 단위로 바꿨다. `atempo` priming과 `atrim`/`apad` 경로는 변경하지 않았다.
  - non-ignored 회귀 테스트 `split_audio_segments_keep_sample_exact_seams` 추가: 48 kHz stereo 2000 Hz·진폭 0.3 WAV를 2.002초 참조 1클립과 4개 연속 분할 클립으로 각각 실제 `render_core()` H.264/AAC 내보내기한 뒤, 디코딩한 stereo f32 PCM을 샘플 단위로 비교한다. seam 피크·seam RMS·전체 max/RMS 차이·디코드 프레임 수·ffprobe 스트림과 길이를 측정한다. 빠른 단위 테스트 `audio_delay_uses_exact_48k_sample_counts`도 추가했다.
- **수정 전/후 실측** (`/mnt/ssd120/evidence/fullmoon-studio/split-audio-delay/`):
  - fixture: 640×360@30 H.264 + 48 kHz stereo AAC, 2.002초, 2000 Hz 사인 진폭 0.3, 세그먼트 `start/duration = 0/0.5005, 0.5005/0.5005, 1.0010/0.5005, 1.5015/0.5005`. `audioTrim`은 양쪽 모두 `1.0`.
  - 수정 전(`pre-fix/summary.json`, `pre-fix-test.log`): `maxAbsDiff=0.3017`, `rmsDiff=0.00579`, `maxSeamPeakDeltaDb=5.93`, `maxSeamRmsDiff=0.08748`, 전역 피크 `-9.65 dB` vs `-4.53 dB`(Δ`5.12 dB`). seam 0.5005초 피크 `0.3000 → 0.5936`(Δ`5.93 dB`), 디코드 프레임은 `96256` vs `96256`(Δ0), 길이 차이 `0.0s`, 비디오 `h264`·오디오 `aac` 2ch/48 kHz. `pass=false` — 회귀 테스트 **FAILED**.
  - 수정 후(`post-fix/summary.json`, `post-fix-test.log`): `adelay=24024S/48048S/72072S`, `maxAbsDiff=0.0`, `rmsDiff=0.0`, `maxSeamPeakDeltaDb=0.0`, `maxSeamRmsDiff=0.0`, 전역 피크 `-9.65 dB` 동일, 디코드 프레임 `96256` vs `96256`, 길이 차이 `0.0s`, 스트림 동일. 참조와 분할 렌더의 디코딩 PCM이 **완전히 일치**했고 `pass=true` — 회귀 테스트 **PASS**.
  - 증거 파일: `pre-fix/`·`post-fix/`의 `reference.mp4`, `split.mp4`, `reference.filter.txt`, `split.filter.txt`, `tone-2k.wav`, `*.ffprobe.json`, `*.render-result.json`, `summary.json`, 그리고 `pre-fix-test.log`, `post-fix-test.log`.
- **검증**:
  - `cargo test --offline -j 2 studio` → **39 passed / 0 failed / 21 ignored**(`cargo-test-studio.log`; 신규 단위·실렌더 회귀 2건 포함).
  - `PATH=/opt/node22/bin:$PATH npm test` → **171 passed / 0 failed**(`npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과(`index-D5swCzU-.js` 497.09 kB / gzip 157.52 kB, `npm-build.log`).
  - `git diff --check` 통과. 테스트용 Vite/Chromium/FFmpeg/ffprobe 잔여 프로세스 0개. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉.
- **한계(정직)**:
  - 실측은 2.002초 640×360 합성 H.264/AAC와 4개 오디오 트랙 분할 클립 기준이다. 비디오 클립 내장 오디오를 UI에서 마우스로 분할하는 E2E나 실사 소재 전체 구간 검증은 아니다.
  - 이번 패치는 클립 **시작 지연의 정수 ms 반올림**을 고쳤다. 테스트 시작점은 0.5 ms(24 samples) 그리드에 정확히 놓인 값이며, UI가 만드는 0.1 ms 미만 임의 시각은 기존 `atrim`/`apad`의 `{:.4}` 필터 문자열 정밀도(최대 0.05 ms)를 그대로 거친다.
  - 0% 볼륨 세그먼트, 급격한 크로스페이드 전환, 전 구간 음소거 시 오디오 스트림 존재 여부는 이번 수정·실측 범위에 포함하지 않았다. 선택한 실제 결함은 연속 분할 seam 중첩/공백 팝이다.

### 실결함 수정: 무음 비디오와 유음 클립 혼합 내보내기에서 오디오 필터그래프 실패 (2026-12-31)

- **원인**:
  - 정상 import된 무음 비디오(`has_audio=false`)는 이미 그래프에서 오디오 입력을 열지 않았지만, **브라우저 0×0 메타데이터 재분류·구 프로젝트 복원 등으로 무음 녹화본이 `kind=audio`, `hasAudio=true`로 남은 stale 메타데이터**에서는 `probe_media(..., StudioAssetKind::Audio)`가 ffprobe 결과와 무관하게 `has_audio = true`를 강제했다. `effective_asset_kind()`도 `Video→Audio` 단방향 재분류만 해 `Audio+video-only`를 되돌리지 못했다.
  - 그 결과 무음 녹화본이 유음 클립과 같은 타임라인에 있으면 AAC true-peak probe/내보내기 필터그래프가 오디오 스트림이 없는 입력을 `[i:a]`로 참조해 FFmpeg가 `matches no streams ... Error binding filtergraph inputs/outputs: Invalid argument`로 실패했고, 오디오 트랙 루프는 음소거/무음 클립에도 불필요한 input을 추가했다.
- **수정(`launcher/src-tauri/src/studio.rs`만 변경, Rust 프로덕션 그래프 + 테스트)**:
  - `effective_asset_kind()`를 양방향으로 보완: `Audio` + video stream만 있음 + audio stream 없음 → `Video`.
  - `probe_media()`의 `StudioAssetKind::Audio` 분기에서 `has_audio = true` 강제를 제거해 ffprobe stream truth를 유지.
  - visual track의 `StudioClipKind::Audio` 처리에서 asset의 picture/audio 실재와 `clip.volume > 0.0001`을 판정해, 무음 녹화본은 화면(picture)만 `build_media_layer`로 내보내고 오디오 노드/입력은 열지 않는다. picture·audio 둘 다 없으면 input 자체를 추가하지 않는다.
  - media clip의 `has_clip_audio`에 `clip.volume > 0.0001`을 반영하고, audio-only track 루프는 `!asset.has_audio || clip.volume <= 0.0001` 클립의 input 추가를 건너뛴다.
  - 회귀 테스트 `silent_video_mixed_with_audio_clip_exports_full_audio_stream` 추가. 실제 FFmpeg로 2초 무음 `testsrc2` H.264 MP4와 2초 440 Hz 48 kHz stereo WAV를 만들고, 자산을 stale 상태(`kind=Audio`, `has_audio=true`)로 오염시킨 뒤 두 배치를 `render_core()`로 실제 내보내기한다. (A) 무음 녹화본이 video track + 톤이 audio track, (B) 무음 녹화본이 audio track의 `Audio`-kind 클립 + 같은 트랙에 톤.
- **수정 전/후 실측** (`/mnt/ssd120/evidence/fullmoon-studio/mixed-silent-audio/`):
  - fixture/타임라인: `silent-recording.mp4`(비디오만, 2.0초) + `tone-440.wav`(440 Hz, 48 kHz stereo, 2.0초), 타임라인 4.0초, `audioTrim=1.0`.
  - 수정 전(`pre-fix/summary.json`, `pre-fix-test.log`): `resolvedSilentAsset={kind:audio, hasAudio:true}`, `staleAssetProbe.reportsSilentVideo=false`. 두 케이스 모두 `AAC true-peak probe failed ... matches no streams / Error binding filtergraph inputs/outputs: Invalid argument`로 실패, `pass=false` — 회귀 테스트 **FAILED**.
  - 수정 후(`post-fix/summary.json`, `post-fix-test.log`): `resolvedSilentAsset={kind:video, hasAudio:false}`, `staleAssetProbe={kind:video, hasAudio:false, reportsSilentVideo:true}`. 케이스 A는 그래프가 톤을 `[1:a]`만 참조하고 무음 입력 `[0:a]`는 부재, 케이스 B는 무음 input을 완전히 건너뛰어 톤을 `[0:a]`만 참조(`[1:a]` 부재). 두 케이스 모두 H.264 + AAC 2ch/48 kHz, 비디오/오디오 길이 **4.0s / 4.0s**, 디코딩 오디오 프레임 `192512`, 무음 구간(0~2s) 피크 **0.0 (-120 dB)**, 톤 구간(2~4s) 피크 **0.30024 (-10.45 dB)**, `pass=true` — 회귀 테스트 **PASS**.
  - 증거 파일: `pre-fix/`·`post-fix/`의 `summary.json`, `*.filter.txt`, `*.ffprobe.json`, `*.render-result.json`, `*.mp4`(post), `*.error.txt`(pre), 그리고 `pre-fix-test.log`, `post-fix-test.log`, `cargo-test-studio.log`, `npm-test.log`, `tsc.log`, `npm-build.log`, `environment.txt`.
- **검증** (Haswell 4 logical cores, FFmpeg 7.1.5, Node v22.16.0):
  - `cargo test --offline -j 2 studio` → **40 passed / 0 failed / 21 ignored**(`cargo-test-studio.log`; 신규 실렌더 회귀 포함).
  - `PATH=/opt/node22/bin:$PATH npm test` → **171 passed / 0 failed**(`npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`tsc.log`).
  - `PATH=/opt/node22/bin:$PATH npm run build` → 통과(`index-D5swCzU-.js` 497.09 kB / gzip 157.52 kB, `npm-build.log`).
  - `git diff --check` 통과. 테스트용 Vite/Chromium/FFmpeg/ffprobe 잔여 프로세스 0개. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉.
- **한계(정직)**:
  - 정상적으로 `has_audio=false`로 import된 무음 클립 혼합은 수정 전 HEAD에서도 대부분 통과했다. 이번 결함은 stale/legacy 프로젝트 메타데이터와 audio track에 들어간 무음 클립 경로에서 재현·수정한 것이다.
  - 실측은 320×320 2초 합성 무음 H.264와 2초 440 Hz WAV의 실제 FFmpeg 렌더이며, UI에서 무음 녹화본을 드래그해 혼합 배치하는 브라우저 E2E는 포함하지 않았다.

### 실결함 수정: 저프레임 원본의 꼬리 프리즈 헤드 트림이 마지막 프레임 대신 캔버스로 내보내지던 문제 (2026-12-31)

- **원인**:
  - `trimClip()`으로 클립 헤드를 tail freeze 안쪽까지 당기면 `sourceStart=원본 끝(2.0s)`, `sourceSpan=0`, `freeze=1.5`, `duration=1.5`인 프리즈 전용 클립이 된다(위 `effective_source_range()` 수정으로 export도 `trim=end_frame=1,tpad=stop_mode=clone` 경로를 탄다).
  - 그러나 `clip_source_timing()`은 freeze-only 클립에서도 `sourceStart`를 `duration - 0.001`로 클램프해 FFmpeg `-ss`에 넣었다. 15fps 2초 원본의 마지막 디코더블 프레임은 `1.9333s`인데 `-ss 1.999`는 사실상 EOF를 넘어가, `trim=end_frame=1`이 빈 입력을 받고 `tpad=stop_mode=clone`이 복제할 프레임 없이 **다크 캔버스 `[7,11,26]`** 만 1.5초간 출력했다(수정 전 실제 디코드 RGB `[6,10,25]`).
  - 같은 이유로 컨테이너 오디오가 비디오보다 길게 남는 파일은 `ffprobe format.duration`(= 오디오 끝)으로 마지막 프레임을 계산하면 60fps에서도 비디오 EOF를 넘을 수 있었다.
- **수정(TS/Rust)**:
  - `launcher/src-tauri/src/studio.rs`:
    - `last_video_frame_time(duration, fps)`: 상수 프레임률 원본의 마지막 디코더블 프레임 타임스탬프 `(floor(duration*fps + 1e-3) - 1) / fps`.
    - `clip_source_timing()`: freeze-only 클립(`source_span<=0.0001 && freeze>0.002 && duration<=freeze+0.06`)은 `sourceStart`를 마지막 프레임으로 클램프한 뒤 기존 프레임 정렬(`align_source_start_to_frame`)을 적용한다. 소스 중간에 있는 freeze-only 클립(예: `sourceStart=1.0`)은 그대로다.
    - `MediaProbe`/`ResolvedMedia`에 ffprobe **video stream duration**(`video_duration_sec`)을 추가해 freeze 클램프에는 비디오 스트림 길이(없으면 컨테이너 길이)를 사용한다. 클립/소스 경계(`duration_sec`)는 기존 컨테이너 길이를 유지한다.
    - 단위 테스트 `freeze_only_clip_seeks_to_last_frame_at_source_end`(15/30/60fps + 60fps 비디오 2s·컨테이너 30s 오디오 오버행), 실제 FFmpeg 회귀 테스트 `freeze_only_head_trim_keeps_held_frame_for_low_fps_sources` 추가. 후자는 15fps 640×360 2초 H.264/AAC(앞 1초 빨강, 마지막 프레임 초록)를 실제로 만들고 production `resolve_project_media()` + `render_core()`로 내보내 RGB·길이·코덱·무음·그래프·SHA256을 기록한다.
  - `launcher/src/studio/model.ts` / `launcher/src/screens/StudioPreview.tsx`: `lastFrameTimestamp()`·`previewSourceTarget()`를 추가해 프리뷰도 freeze-only 홀드를 같은 마지막 소스 프레임으로 클램프한다. `launcher/scripts/studio-contract.test.ts`에 `E3: preview source target clamps freeze-only holds to the last source frame` 계약 테스트를 추가.
- **수정 전/후 실측** (`/mnt/ssd120/evidence/fullmoon-studio/freeze-eof-tail-trim/`, `SHA256SUMS` 포함):
  - 픽스처: `freeze-eof-15fps.mp4` 640×360@15fps 2.0s(30프레임, 마지막 프레임 `1.9333s` 초록 평균 RGB `[0,177,0]`), H.264/AAC 48kHz stereo. 픽스처 sha256 `4b78af12…c42a34e2`(재생성 일치 확인).
  - 수정 전(`pre-fix/`, `pre-fix-test.log`; `fd2e21d` 프로덕션 코드에 동일 테스트 적용): `plannedInputStart=1.9990`, 그래프는 동일하게 `trim=end_frame=1`+`tpad=stop_mode=clone`+`anullsrc`, 출력 `H.264+AAC 2ch/48kHz`, 비디오/오디오 `1.5s/1.5s`, 오디오 피크 `-120.0 dB`였지만 0.25s·1.00s 프레임 RGB가 모두 `[6,10,25]`(캔버스)로 `frames=false` → **회귀 테스트 FAILED, `pass=false`**, 출력 sha256 `70e67445…d02fe73`.
  - 수정 후(`post-fix/`, `post-fix-test.log`): `plannedInputStart=1.9332`(=`29/15 - 0.0001`), 필터그래프 구조는 동일(해시 `7f6a9d69…2e782c5`)하고 입력 `-ss`만 마지막 프레임으로 이동했다. 0.25s·1.00s 프레임 RGB 모두 `[0,175,0]`(기대 `[0,177,0]`, 오차 ≤24), 출력 H.264+AAC 2ch/48kHz, 비디오/오디오 `1.5s/1.5s`, 오디오 피크 `-120.0 dB` → **회귀 테스트 PASS, `pass=true`**, 출력 sha256 `deb31947…dba41649d`.
- **검증** (Haswell 4 logical cores, FFmpeg 7.1.5, Node v22.23.5):
  - `cargo test --offline -j 2 studio` → **42 passed / 0 failed / 21 ignored**(`cargo-test-studio.log`).
  - `npm test` → **172 passed / 0 failed**(`npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`tsc.log`).
  - `npm run build` → 통과(`index-gBBZhCoo.js` 497.41 kB / gzip 157.64 kB, `npm-build.log`).
  - `git diff --check` 통과. 테스트용 FFmpeg/ffprobe/Vite/Chromium 잔여 프로세스 0개. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉.
- **한계(정직)**:
  - 실측은 640×360@15fps 2초 합성 H.264/AAC 픽스처의 production `render_core()` 내보내기이며, UI 드래그 트림 E2E나 실사 가변 프레임률(VFR) 소재 검증은 아니다.
  - 프리뷰 클램프는 브라우저 메타데이터의 `asset.durationSec`(컨테이너 길이)를 쓰고, Rust는 ffprobe 비디오 스트림 길이를 쓴다. 오디오가 비디오보다 긴 컨테이너에서 freeze-only 클립의 프리뷰 `<video>` seek가 export보다 뒤로 갈 수 있으나, 이번 실측 범위의 15fps 2s 픽스처에서는 동일하다.
  - ≥20fps 소재는 수정 전과 같은 프레임(`(frames-1)/fps - 0.0001`)으로 시킹한다. 이번 수정은 20fps 미만에서 50ms end guard가 마지막 프레임을 넘어서던 경우를 없앤다.

### 실결함 수정: 오디오가 비디오보다 긴 컨테이너의 미디어 클립 꼬리가 캔버스로 내보내지던 문제 (2026-12-31)

- **원인**:
  - `probe_media()`는 컨테이너 길이(`duration_sec`, 오디오 끝)와 비디오 스트림 길이(`video_duration_sec`, 비디오 끝)를 모두 읽지만, 일반 미디어 클립의 `sourceSpan`은 컨테이너 길이를 쓴다. 예를 들어 30fps 2.0초 비디오 + 2.1초 오디오 MP4는 `duration_sec=2.1`, `video_duration_sec=2.0`이다.
  - `build_media_layer()`의 일반 경로는 명시적 `clip.freeze`가 있을 때만 `tpad=stop_mode=clone`을 붙였다. 따라서 2.0초에서 비디오 입력이 EOF로 끝나면 `overlay_layer(..., eof_action=pass)`가 레이어를 끝내고 2.0~2.1초 구간에 다크 캔버스 `[7,11,26]`(실제 H.264 디코드 RGB `[6,10,25]`)가 노출됐다. 오디오 꼬리는 계속 재생되지만 프리뷰 `<video>`가 마지막 프레임을 유지하는 것과 달리 내보내기만 캔버스로 바뀌었다.
- **수정(`launcher/src-tauri/src/studio.rs`만 변경, Rust 프로덕션 그래프 + 테스트)**:
  - `video_tail_hold_seconds(asset, timing, speed)`를 추가해 비디오 자산의 `source_span - (video_duration_sec - input_start)` 부족분을 계산하고, `speed`를 반영한 출력 시간 도메인의 클론 홀드(0.5ms 미만은 무시)를 반환한다.
  - `build_media_layer()`의 일반 미디어 경로에서 기존 `clip.freeze.min(30.0)`와 비디오 스트림 꼬리 홀드를 하나의 `tpad=stop_mode=clone:stop_duration=...`으로 합쳐 `trim=duration=clip_duration` 전에 적용한다(홀드는 `clip_duration`으로 상한). 비디오 스트림이 소스 구간을 덮는 일반 파일은 기존 경로와 동일하게 `tpad`가 붙지 않는다. 오디오 체인은 컨테이너 `source_span`을 그대로 사용해 꼬리 오디오가 유지된다.
  - 빠른 단위 테스트 `video_tail_hold_tracks_audio_overhang_and_speed`와 실제 FFmpeg 회귀 테스트 `audio_overhang_media_clip_holds_last_video_frame` 추가. 후자는 640×360@30 2.0초 초록 H.264(60프레임)와 2.1초 440Hz 48kHz stereo AAC를 실제로 생성하고, production `import_media_in()`→`resolve_project_media()`→`render_core()`로 내보내 1.95s/2.02s/2.05s RGB, 길이, 프레임 수, 꼬리 오디오 피크, 그래프, SHA256을 기록한다.
- **수정 전/후 실측** (`/mnt/ssd120/evidence/fullmoon-studio/audio-overhang-tail-hold/`, `SHA256SUMS` 포함):
  - 픽스처: `audio-overhang.mp4` 컨테이너 **2.1s**, 비디오 스트림 **2.0s**(60프레임), 오디오 스트림 **2.1s**(48kHz, 2ch). 픽스처 sha256 `b51f1e18…598501f7`.
  - 수정 전(`pre-fix/summary.json`, `pre-fix-test.log`; HEAD `1d4a64b` 프로덕션 코드에 동일 회귀 테스트 적용): `plannedInputStart=0.0`, 그래프에 `tpad` 없음(`graphTailHold=false`). 출력은 H.264+AAC 2ch/48kHz, 비디오/오디오 **2.1s/2.1s**, 63프레임이었지만 1.95s RGB `[0,252,0]` → 2.02s `[6,10,25]` → 2.05s `[6,10,25]`로 꼬리가 캔버스였다. 꼬리 오디오(2.0~2.1s) 피크는 `-20.8 dB`로 유지됐지만 `frames=false` → **회귀 테스트 FAILED, `pass=false`**. 출력 sha256 `a1ad23df…048fe7e7`, 필터 sha256 `50e132dc…d279b417`, 렌더 실측 `2178.2 ms`.
  - 수정 후(`post-fix/summary.json`, `post-fix-test.log`): 동일 픽스처·요청에서 그래프가 `[0:v]trim=start=0:duration=2.1000,setpts=(PTS-STARTPTS)/1.0000,fps=30,tpad=stop_mode=clone:stop_duration=0.1000,trim=duration=2.1000,...`로 바뀌었다(`graphTailHold=true`). 1.95s/2.02s/2.05s RGB가 모두 `[0,252,0]`(기대 `[0,254,0]`, 오차 2 ≤ 24)로 마지막 비디오 프레임을 유지했고, H.264+AAC 2ch/48kHz, 비디오/오디오 **2.1s/2.1s**, 63프레임, 꼬리 오디오 피크 `-20.8 dB` → **회귀 테스트 PASS, `pass=true`**. 출력 sha256 `b7dda8db…7a3f8e4d`, 필터 sha256 `5622b5bc…721a918b`, 렌더 실측 `2179.6 ms`.
  - 증거 파일: `pre-fix/`·`post-fix/`의 `summary.json`, `filter.txt`, `fixture.mp4`, `source.ffprobe.json`, `output.mp4`, `output.ffprobe.json`, `render-result.json`, 그리고 `pre-fix-test.log`, `post-fix-test.log`, `cargo-test-studio.log`, `npm-test.log`, `tsc.log`, `npm-build.log`, `environment.txt`, `SHA256SUMS`.
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5):
  - `cargo test --offline -j 2 studio` → **44 passed / 0 failed / 21 ignored**(`cargo-test-studio.log`; 신규 실렌더·단위 회귀 포함).
  - `npm test` → **172 passed / 0 failed**(`npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`tsc.log`).
  - `npm run build` → 통과(`index-gBBZhCoo.js` 497.41 kB / gzip 157.64 kB, `npm-build.log`).
  - `git diff --check` 통과. 테스트용 FFmpeg/ffprobe/Vite/Chromium 잔여 프로세스 0개. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실측은 640×360@30 2.0초 합성 H.264 + 2.1초 AAC 픽스처의 production `render_core()` 내보내기이며, 실제 레코더 파일·VFR 소재·UI E2E 검증은 아니다. 픽스처 수치는 합성 테스트 조건이다.
  - 이번 홀드는 클립 입력 시작점이 비디오 EOF 이전인 경우를 고친다. `source_start`가 이미 비디오 EOF 이후인 오디오-only 오버행 구간에서 시작하는 클립은 FFmpeg `-ss`가 비디오 프레임을 하나도 만들지 않아 `tpad=clone`이 복제할 프레임이 없으므로 별도 설계가 필요하다(이번 회귀 범위 밖).
  - 스트림 `duration`은 ffprobe가 보고한 값을 사용한다. 오디오/비디오 스트림 길이가 컨테이너와 다른 실사 VFR·비정상 타임스탬프 파일에서는 추가 검증이 필요하다.

### 실결함 수정: 96개 이상 키프레임 애니메이션이 FFmpeg 내보내기에서 누락되던 문제 (2027-01-01)

- **원인**:
  - 편집기와 프로젝트 정규화는 클립당 키프레임을 최대 256개까지 보존하고, 프리뷰 `transformAt()`은 모든 구간을 선형/ease-in-out 보간한다. 반면 Rust `keyframe_value_expr_with_var()`는 FFmpeg 표현식 길이를 줄이려고 `sorted.len() > 48`일 때 `step_by(len / 48)`로 키프레임을 솎아냈다.
  - 실제로는 49~95개는 `step=1`이라 그대로였고 96개부터 `step=2`가 되어 홀수 인덱스 키프레임이 사라졌다. 256개 상한에서도 5개 중 4개가 버려져 위치·스케일·회전 키프레임이 프리뷰와 다른 내보내기를 만들었다. 예를 들어 30fps 프레임 경계마다 좌우로 번갈아 점프하는 96개 위치 키프레임은 홀수 프레임에서 프리뷰 `posX=+0.85`인데 내보내기는 이전 짝수 값을 유지했다.
  - 단순히 선형 `if()` 체인을 늘리면 FFmpeg 7.1.5 표현식 파서가 중첩 한도를 넘어 `Missing ')' or too many args`로 실패하므로, 키프레임을 버리지 않으면서 식 깊이를 낮추는 방식이 필요했다.
- **수정(`launcher/src-tauri/src/studio.rs`만 변경, Rust 프로덕션 그래프 + 테스트)**:
  - `keyframe_value_expr_with_var()`에서 48개 샘플로 줄이던 `step_by` 로직을 제거해 정규화된 키프레임 전체를 내보내기 표현식에 반영했다.
  - `keyframe_segment_expr()`로 각 인접 구간의 기존 선형/ease-in-out 공식을 그대로 만들고, `keyframe_expr_tree()`가 구간 배열을 균형 이진 탐색 트리의 `if(lt(t, split), left, right)`로 결합한다. 첫/마지막 시각 바깥은 기존과 동일하게 첫/마지막 키프레임 값으로 클램프한다. 256개에서도 표현식 분기 깊이가 `O(log n)`이고 구간 선택 평가는 최대 8회 수준이라 기존 48단 선형 체인보다 평가 부담도 작다.
  - 단위 회귀 테스트 `editor_limit_keyframes_emit_one_search_branch_per_keyframe`은 256개(선형/ease-in-out 혼합) 위치 키프레임에서 `if(lt(` 분기가 정확히 256개(254개 구간 분기 + 2개 경계 가드)이고 첫/끝 구간이 남는지 검증한다.
  - 실제 FFmpeg 회귀 테스트 `dense_position_keyframes_keep_every_segment_in_ffmpeg_export`는 320×320, 30fps, 32×32 초록 PNG를 `scale=0.25`로 96개 위치 키프레임과 함께 production `render_core()`로 내보낸다. 31번·63번 프레임의 초록 박스 실제 중심 X와 프리뷰 `keyframe_value_at()` 기준 중심 X를 비교하고, 필터·ffprobe·MP4·SHA256을 기록한다.
- **수정 전/후 실측** (`/mnt/ssd120/evidence/fullmoon-studio/dense-keyframes/`, `SHA256SUMS` 포함):
  - 픽스처: `320×320`, 30fps, 3.2초, 32×32 초록 PNG, `scale=0.25`, `fit=contain`, 96개 위치 키프레임(`index/30`초마다 `-0.85`/`+0.85` 교대), `posX=0.0`.
  - 수정 전(`pre-fix/summary.json`, `pre-fix/test.log`; HEAD `96e126e` 프로덕션 코드에 동일 회귀 테스트 적용): 31번 프레임(1.0333s)과 63번 프레임(2.1s) 모두 기대 중심 X **276.96px**에 대해 실제 **42.5px**(초록 bbox `[3,120,82,199]`), 오차 **234.46px**, 필터그래프 6,357자, `pass=false` — 회귀 테스트 **FAILED**. 출력 sha256 `54b58d2e…94fbe8e7`, 필터 sha256 `d75a3b8f…b1238c64`.
  - 수정 후(`post-fix/summary.json`, `post-fix/test.log`): 같은 프레임에서 실제 중심 X **275.5px**(초록 bbox `[236,120,315,199]`, 기대 276.96px, 오차 **1.46px ≤ 5px**)로 프리뷰와 일치했고, 필터그래프는 11,950자로 모든 구간을 포함하면서 256 키프레임에서도 제한된 깊이를 유지한다. `pass=true` — 회귀 테스트 **PASS**. 출력 sha256 `4f48bbd5…3a3786a9`, 필터 sha256 `77538fa4…ef8e37db8`.
  - 증거 파일: `pre-fix/`·`post-fix/`의 `summary.json`, `filter.txt`, `fixture.png`, `output.mp4`, `output.ffprobe.json`, `render-result.json`, `test.log`, 그리고 `verification/`의 `cargo-test-studio.log`, `npm-test.log`, `tsc.log`, `npm-build.log`, `environment.txt`, `change.patch`, `SHA256SUMS`.
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5):
  - `cargo test --offline -j 2 studio` → **46 passed / 0 failed / 21 ignored**(`verification/cargo-test-studio.log`; 신규 256개 단위 테스트와 실제 FFmpeg 회귀 포함).
  - `npm test` → **172 passed / 0 failed**(`verification/npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`index-gBBZhCoo.js` 497.41 kB / gzip 157.64 kB, `verification/npm-build.log`).
  - `git diff --check` 통과. 테스트용 FFmpeg/ffprobe/Vite/Chromium 잔여 프로세스 0개. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실제 FFmpeg 픽셀 실측은 96개 선형 키프레임·위치 축 단일 케이스다. 256개 한도는 별도 단위 테스트로 분기 수·구간 보존·표현식 크기(<40,000자)를 확인했고, 스케일(`zoompan`)·회전(`rotate`)도 같은 `keyframe_value_expr_with_var()` 경로를 쓰지만 각각의 실렌더는 이번 범위에 포함하지 않았다.
  - 실시간 64트랙 프리뷰 성능 재측정이나 UI 드래그 E2E는 이번 범위가 아니다. 수정은 내보내기 필터그래프의 키프레임 보존·표현식 깊이에만 국한되며 TS 프리뷰 경로는 변경하지 않았다.

### 실결함 수정: 16:9 프로젝트에서 배경 블러가 프리뷰에만 빠지던 문제 (2027-01-01)

- **원인**:
  - Inspector 효과 탭의 `쇼츠 배경 블러` 토글은 프로젝트 비율과 무관하게 노출되고 `clip.backgroundBlur=true`를 저장한다(타임라인에도 `BLUR` 배지가 붙는다). TS `presetToRenderRequest()`는 Shorts 프리셋에서 이 값을 켜고, 16:9 프리셋(YouTube 1080p/4K, Discord 등) 렌더 복사본에서는 사용자가 켠 값을 그대로 유지한다. Rust `build_media_layer()` 역시 `clip.background_blur`만 보고 캔버스 비율과 무관하게 `boxblur` 배경 레이어를 합성하며, 단위 테스트 `background_blur_normalizes_zoom_and_radius_to_canvas`가 1280×720(16:9) 케이스까지 잠그고 있다.
  - 그런데 `StudioPreview.tsx`는 `.studio-layer-bg`를 `shorts && clip.backgroundBlur`로 감싸 **9:16에서만** 배경 블러 레이어를 마운트했다. 그래서 16:9 프로젝트에서는 세로/정사각 클립의 좌우 필러박스 바가 스테이지 void로 남고, 같은 문서를 FFmpeg로 내보내면 바가 블러로 채워졌다. 프리뷰-내보내기 정밀도 불일치이며, 토글을 켜도 16:9 프리뷰에서는 아무 변화가 없어 기능이 동작하지 않는 것처럼 보였다.
  - CSS 쪽은 이미 캔버스 상대 지오메트리였다. `.studio-layer-bg { inset: -8%; filter: blur(calc(0.0185185 * min(100cqw, 100cqw / var(--stage-ratio, 1.7777778)))) saturate(1.15) }`이고 스테이지가 16:9일 때 `--stage-ratio: 1.7777778`을 넣으므로, 잘못된 것은 마운트 게이트 한 곳뿐이었다.
- **수정(`launcher/src/screens/StudioPreview.tsx` + 계약 테스트 + Rust ignored 증거 테스트; Rust 프로덕션 그래프 무변경)**:
  - `.studio-layer-bg` 조건에서 `shorts &&`를 제거해 `clip.backgroundBlur && (kind media|image)`이면 어떤 비율에서도 Rust처럼 배경 레이어를 마운트한다. `previewMediaEqual`·`syncVideo` effect 의존성(배경 `<video>` seek/rate 동기화, `0.82 × transitionAlpha`)은 그대로라 16:9에서도 9:16과 같은 페이드·동기화 의미를 따른다. 관련 주석의 "9:16" 문구를 실제 동작에 맞게 고쳤다.
  - 계약 테스트 `E3: background blur preview layer follows clip.backgroundBlur on 16:9 too` 추가: `.studio-layer-bg` 직전 조건이 `clip.backgroundBlur`를 쓰고 `shorts`에 묶이지 않는지, CSS가 `--stage-ratio`(16:9=1.7777778)로 반지름을 정규화하는지, Rust `build_media_layer()`와 16:9 1280×720 단위 테스트가 비율 무관 합성을 잠그는지, `presetToRenderRequest(project, "youtube-1080p60")`이 16:9 렌더 복사본에서 명시적 `backgroundBlur`를 유지하는지 단언한다.
  - 실제 FFmpeg 증거 테스트 `background_blur_16x9_preview_parity_evidence`(ignored) 추가: TS 모델이 만든 `project.json`(640×360·30fps·16:9·정사각 PNG·`backgroundBlur=true`)을 `render_core()`로 실제 내보내고, 헤드리스 Chromium이 측정한 프리뷰 스테이지 픽셀과 비교한다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/blur-16x9-parity/`, `SHA256SUMS` 포함):
  - 픽스처: 360×360 6색 세로 줄무늬 PNG(`fixtures/blur-square-stripes.png`). 16:9(`?studio=stress` → 새 빈 프로젝트)에 업로드·타임라인 추가 후 Inspector 효과 탭에서 `쇼츠 배경 블러` ON. 프리뷰 스테이지 760×428(Chromium 1259, 1600×1000, mock core, 오류 0). 좌우 필러박스 바(가로 7~17% / 84~96%, 세로 35~65%)와 중앙(46~54%) 평균 RGB를 샘플링했다.
  - 수정 전(`pre-fix/browser.json`, `pre-fix/pre-fix-stage-blur-on.png`): 토글 `aria-checked=true`·클립 배지 `BLUR`인데도 `.studio-layer-bg` **0개**, 좌측 바 **[5,6,8]**, 우측 바 **[5,6,8]**로 blur OFF 상태와 완전히 동일(토글 전후 델타 **0.0**)했다. 중앙은 **[55,195,144]**로 정상.
  - 수정 후(`post-fix/browser.json`, `post-fix/post-fix-stage-blur-on.png`): `.studio-layer-bg` **1개**, `filter: blur(7.89583px) saturate(1.15)`·`opacity: 0.82`·바운드 879.25×493.56. 좌측 바 **[197,101,29]**, 우측 바 **[126,53,180]**, 중앙 **[55,195,144]**(전경 변화 없음). 토글 OFF 시 배경 레이어 **0개**·바 **[5,6,8]**로 복귀(토글 델타 **192.0**), 오류 **0**.
  - 실제 FFmpeg(`pre-fix/ffmpeg.json`·`post-fix/ffmpeg.json`, `render_core()` 640×360@30, `libx264` 31,756 B): 필터그래프에 `[bgraw2]scale=742:418:force_original_aspect_ratio=increase,crop=640:360,boxblur=8:2,eq=saturation=1.15,format=rgba,colorchannelmixer=aa=0.8200,setpts=PTS+0.0000/TB[bglayer4]` + `overlay=format=gbrp:x=0:y=0`가 포함된다(16:9에서도 `boxblur=8` = 24×360/1080). 내보내기 바 픽셀은 좌 **[193.63,102.80,27.53]**, 우 **[122.18,52.95,177.56]**, 중앙 **[54.0,194.0,144.5]**로 수정 전/후 동일하다.
  - 프리뷰-내보내기 채널 최대 델타: 수정 전 좌 **188.63**·우 **169.56**(중앙 1.0) → 수정 후 좌 **3.37**·우 **3.82**(중앙 1.0). 두 단계 모두 `ffmpeg.json`의 `pass=true`(수정 전은 불일치 재현, 수정 후는 일치 확인). `comparison.json`에 전/후 요약과 필터·MP4·브라우저 리포트 SHA256을 기록했다.
  - 회귀 테스트: `node --experimental-strip-types --test scripts/studio-contract.test.ts` 수정 전 **116 pass / 1 fail**(`the blur layer must not be gated on the 9:16 aspect`) → 수정 후 **117 pass / 0 fail**(`pre-fix/contract-test.log`, `post-fix/contract-test.log`).
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5):
  - `npm test` → **173 passed / 0 failed**(`verification/npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`index-CW3aaHj4.js` 497.41 kB / gzip 157.64 kB, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **46 passed / 0 failed / 22 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트는 ignored 1건 추가).
  - 테스트용 Vite(5947)·Chromium은 실행 스크립트 트랩으로 즉시 종료했고 잔여 프로세스 0개·포트 5947 닫힘 확인. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실측은 16:9·정지 재생(플레이헤드 0s)·정사각 PNG 클립 1개 조건이다. 16:9에서의 영상 배경 레이어 재생 동기화, 다중 클립·키프레임 스케일 변형 중 바 픽셀, 4K 캔버스는 이번 범위에서 렌더 실측하지 않았다(같은 마운트 경로와 기존 9:16 영상 동기화 테스트가 커버).
  - CSS `blur(7.90px)`와 FFmpeg `boxblur=8`은 반지름 정규화 계수가 완전히 같지는 않아(24/1080 vs 0.0185185) 경계 근처 픽셀은 수 RGB 차이가 남는다. 바 내부 평균은 3~4 수준으로 일치했다.
  - 제품 문구(`쇼츠 배경 블러`)는 그대로다. 이제 16:9에서도 실제로 보이고 내보내기와 일치하지만, 라벨을 "배경 블러"로 바꾸는 카피 변경은 이번 최소 수정 범위 밖이다.

### 실결함 수정: 헤드 트림 시 키프레임 애니메이션이 재매핑되지 않아 프리뷰·FFmpeg 내보내기가 어긋나던 문제 (2027-01-01)

- **원인**:
  - `trimClip(project, clipId, "start", t)`는 클립의 `start`·`duration`·`sourceStart`만 조정하고 `clip.keyframes`의 클립 로컬 시각을 전혀 이동·샘플링하지 않았다. 키프레임은 클립 시작 기준 초 단위이므로, 헤드를 `t`만큼 자르면 남는 애니메이션도 같은 타임라인/소스 순간에 고정되도록 전부 `-t` 재매핑되고 절단점 값은 `at=0` 경계로 샘플링돼야 한다.
  - 4초 클립(0s scale 0.3 → 2s 0.9 → 4s 0.3, linear)을 2초 헤드 트림하면 기대값은 `[0s:0.9, 2s:0.3]`다. 수정 전에는 키프레임이 `[0,2,4]`로 남은 뒤 `normalizeProject()`가 4초 키프레임을 새 duration 2초로 clamp하고 같은 시각의 0.9를 0.3으로 덮어써 `[0s:0.3, 2s:0.3]`가 됐다. 2.5초에서 자르면 원래 0.75로 시작해야 하는데 0.3으로 시작했고, 3.5초에서는 마지막 값이 유지되지 않았다.
  - 같은 컷의 `splitClipAt()` 오른쪽 절반은 `[0s:0.9, 2s:0.3]`로 올바르게 움직였으므로, "헤드 트림 = split 후 왼쪽 폐기"라는 비파괴 편집 계약과도 불일치했다. 또한 키프레임 **사이**를 자를 때 `splitClipAt()`은 경계값을 샘플링하지 않아 오른쪽 절반이 첫 프레임부터 다음 키프레임 값으로 튀었고, 왼쪽 절반도 컷 프레임에서 이전 키프레임 값을 유지했다.
- **수정(`launcher/src/studio/model.ts` + 계약 테스트 + Rust ignored 증거 테스트; Rust 프로덕션 코드 무변경)**:
  - `findKeyframeAt()`·`sampleKeyframeAt()`·`remapHeadKeyframes()`를 추가했다. `sampleKeyframeAt()`은 클립 페이드/전환을 곱하지 않는 키프레임 기준 `posX/posY/scale/rotation/opacity`와 구간의 outgoing easing을 `transformAt()`과 같은 `easingValue()` 규칙으로 보간한다.
  - `trimClip(..., "start", ...)`는 미디어 소스 공개(clamp 포함) 후 실제 `delta = start - prevStart`를 사용해 키프레임을 재매핑한다. 절단점에 키프레임이 정확히 있으면 1 ms 정규화 허용오차로 찾아 id를 보존한 채 `at=0`으로 옮기고, 키프레임 사이면 보간한 새 경계 키프레임을 `at=0`에 만들며, 이후 생존 키프레임은 `at - delta`로 이동한다. 마지막 키프레임 이후를 자르면 절단점 샘플을 `at=0`에 두고 남은 꼬리 구간을 보존한다. 비미디어 헤드 확장처럼 `delta < 0`이면 생존 키프레임을 `-delta`만큼 뒤로 밀어 같은 타임라인 순간을 유지한다. 엔드 트림 동작은 바꾸지 않았다.
  - `splitClipAt()`도 같은 `findKeyframeAt()`/`sampleKeyframeAt()`을 사용해 정확한 키프레임 경계는 양쪽에 복제(오른쪽은 새 id)하고, 키프레임 사이 컷은 양쪽의 컷 프레임에 샘플 경계 키프레임을 넣는다. 이제 `trimClip(head)` 결과와 `splitClipAt(right)` 결과가 동일한 애니메이션 계약을 따른다.
  - 계약 테스트 `E3: head trimming a keyframed clip keeps the animation anchored at the cut` 추가: 키프레임 경계 트림의 시각·스케일·id 보존, `splitClipAt()` 오른쪽 절반과의 일치, 2.5초 경계 샘플(0.75)과 구간 easing 유지, 3.5초 꼬리 보존, 비미디어 헤드 확장 시 키프레임 지연, 엔드 트림 비변경을 단언한다.
  - 실제 FFmpeg 증거 테스트 `keyframe_head_trim_parity_evidence`(ignored) 추가: TS 모델이 생성한 `reference.project.json`과 `trimmed.project.json`을 `render_core()`로 각각 H.264/libx264 렌더하고, 같은 타임라인 프레임(2.0/2.5/3.0/3.5s)의 초록 사각형 bounding box를 비교한다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/kf-head-trim/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: 320×320 단색 `#22C55E` PNG(`fixtures/keyframe-square.png`), 640×360@30·16:9·4초 이미지 클립 1개, linear 키프레임 `0s=0.3 / 2s=0.9 / 4s=0.3`, `youtube-1080p60` 프리셋 요청을 640×360@30·3,500 kbps로 스케일다운한 실제 `render_core()` 렌더. 샘플 시각 2.0/2.5/3.0/3.5s의 참조 스케일은 0.9/0.75/0.6/0.45다.
  - 모델 수정 전(`pre-fix/model.json`): 헤드 트림 키프레임 `[k0@0=0.3, k2@2=0.3]`, 샘플 스케일 `0.3/0.3/0.3/0.3`, `maxTrimVsReferenceScaleDelta=0.6`, `trimmedMatchesSplit=false`(split right는 `0.9/0.75/0.6/0.45`). 계약 테스트 수정 전(`pre-fix/contract-test.log`): **117 pass / 1 fail** — `E3: head trimming a keyframed clip keeps the animation anchored at the cut`.
  - 모델 수정 후(`post-fix/model.json`): 헤드 트림 키프레임 `[k1@0=0.9, k2@2=0.3]`(id 보존), 샘플 스케일 `0.9/0.75/0.6/0.45`, `maxTrimVsReferenceScaleDelta=1.11e-16`, `trimmedMatchesSplit=true`. 계약 테스트 수정 후(`post-fix/contract-test.log`): **118 pass / 0 fail**.
  - 실제 FFmpeg 수정 전(`pre-fix/ffmpeg.json`, `kf-head-trim-pre-fix.mp4`, `kf-head-trim-reference.mp4`): 초록 박스 폭이 참조 **323 / 268 / 216 / 161 px**인데 헤드 트림은 **108 / 108 / 108 / 108 px**로 평탄했다. `maxWidthDeltaPx=215`, `maxHeightDeltaPx=215`, `referenceWidthSpanPx=162` vs `trimmedWidthSpanPx=0`, `pass=true`(불일치 재현). 렌더 로그상 첫 프레임부터 0.3 스케일이 유지됐다.
  - 실제 FFmpeg 수정 후(`post-fix/ffmpeg.json`, `kf-head-trim-post-fix.mp4`, `kf-head-trim-reference.mp4`): 참조·트림 모두 **323 / 268 / 216 / 161 px**다. `maxWidthDeltaPx=0`, `maxHeightDeltaPx=1`, `referenceWidthSpanPx=162`, `trimmedWidthSpanPx=162`, `pass=true`(일치 확인). 두 단계 모두 640×360·30fps·`libx264`·`gpu=false`·ffprobe `h264` 1스트림이다.
  - `comparison.json`에 전/후 모델·FFmpeg 요약과 주요 산출물 SHA256을 기록했고, `SHA256SUMS`로 모든 증거 파일을 검증했다.
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **174 passed / 0 failed**(`verification/npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`index-C7kRgvqF.js` 498.55 kB / gzip 158.06 kB, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **46 passed / 0 failed / 23 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트 1건은 ignored). 별도로 `FULLMOON_KF_TRIM_PHASE=post-fix cargo test ... keyframe_head_trim_parity_evidence -- --ignored` → **1 passed / 0 failed**(`post-fix/ffmpeg-evidence.log`).
  - `git diff --check` 통과. 테스트용 Vite/Chromium은 사용하지 않았고 실행한 Cargo·rustc·FFmpeg·ffprobe 잔여 프로세스 0개, scratch 디렉터리 정리 확인. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실제 FFmpeg 픽셀 실측은 `scale` 키프레임 축(정사각 이미지의 bounding box 폭/높이)과 2.0~3.5초 구간이다. `posX/posY/rotation/opacity`는 같은 `sampleKeyframeAt()` 보간 경로를 쓰지만 각 축을 개별 FFmpeg 렌더로 실측하지는 않았다.
  - UI에서 트림 핸들을 마우스로 드래그하는 E2E가 아니라 실제 TS `trimClip()`·`splitClipAt()` 함수 호출과 그 결과 프로젝트의 실제 FFmpeg 렌더다. 미디어 소스 공개 clamp·스피드·프리즈가 결합된 헤드 확장은 모델 계약 테스트 범위이며 별도 FFmpeg 실측은 하지 않았다.
  - 엔드 트림은 기존 `normalizeProject()`의 duration clamp 동작을 그대로 둔다. 이번 수정은 헤드 트림·비파괴 분할의 애니메이션 앵커 정합성에 한정된다.

### 실결함 수정: 레거시 프로젝트의 미기록 클립 이펙트 필드가 프리뷰 유령 페이드와 네이티브에서 깨지는 저장 파일을 만들던 문제 (2027-01-01)

- **원인**:
  - `normalizeProject()`는 클립의 수치·키프레임·크로마키·캡션/스티커는 정규화했지만, 범용 이펙트 필드 `blend`/`fit`/`colorPreset`/`transition`/`backgroundBlur`/`normalize`/`ducking`은 손대지 않았다. Rust `StudioClip`은 `#[serde(default)]`로 같은 키가 없는 파일을 `Normal/Contain/None/false`로 채우지만(예: `StudioBlend::Normal`, `StudioFit::Contain`, `StudioTransition::None`), TS는 v0·레거시/복구 JSON을 읽어도 이 필드들을 `undefined`로 남겼다.
  - `transitionAlpha()`의 게이트가 `clip.transition !== "none"`이라 **필드가 없는 레거시 클립**을 활성 트랜지션으로 오판했다. 트랙에 클립이 2개 이상이면 `fadeOut = max(fadeOut, transitionDuration=0.35)`가 켜져 프리뷰의 `opacity`와 `clipAudioGain()`(=`volume × transitionAlpha`)이 클립 끝 0.35초 동안 1→0으로 페이드됐다. 같은 문서를 FFmpeg로 내보내면 Rust `clip_fades()`가 `transition.is_active()==false`(serde 기본 None)라 페이드가 없다 → 프리뷰↔내보내기 불일치.
  - 같은 `undefined`가 `coversPreviewStage()`의 `clip.fit === "contain"` 분기를 건너뛰어, 9:16 스테이지의 16:9 MP4(contain, 레터박스)를 "풀프레임 커버"로 오인해 아래 트랙을 프리뷰에서 마운트하지 않았다(FFmpeg는 `StudioFit::Contain` 기본값으로 아래 트랙을 그린다).
  - 손상·수기 편집·복구 파일의 enum 문자열(`"blend":"sparkle"`, `"transition":"spin"` 등)도 `decodeProjectValue()`가 받아들여 그대로 두었다. TS `encodeProjectFile()`은 이를 저장 파일에 그대로 다시 써서, 네이티브 `decode_project_file()`(`serde_json::from_value`)이 `unknown variant`로 거부하는 `.fmproj`를 만들어냈다(네이티브 프로젝트 목록에서도 사라진다).
- **수정(`launcher/src/studio/model.ts` + 계약 테스트 + Rust ignored 증거 테스트; Rust 프로덕션 코드 무변경)**:
  - `STUDIO_BLENDS`/`STUDIO_TRANSITIONS` 목록을 추가하고 `normalizeProject()` 클립 루프에서 7개 이펙트 필드를 Rust serde 기본값과 동일하게 정규화한다: `blend∈{normal,screen,multiply,overlay,lighten}→normal`, `fit∈{contain,cover}→contain`, `colorPreset∈COLOR_PRESETS→none`, `transition∈{none,fade,dissolve,slide,zoom,wipe}→none`, `backgroundBlur/normalize/ducking === true`만 true.
  - 계약 테스트 `E1: legacy clip effect enums normalize to preview/Rust defaults` 추가: 레거시 키 누락 JSON의 7개 기본값, 1.7~1.9667초 프리뷰 alpha/transform opacity/audio gain=1(명시적 `transition:"none"` 참조와 동일), 잘못된 enum·boolean 문자열 clamp, `.fmproj` 저장→재로드 정규값 유지, `fit` 누락 9:16 컷팅이 아래 트랙을 유지함을 단언한다.
  - Rust ignored 증거 테스트 `legacy_clip_defaults_ffmpeg_evidence` 추가: TS 모델이 만든 `reference.project.json`·`legacy.project.json`을 `render_core()`로 실제 H.264 렌더하고, 1.0~1.9667초 테일 프레임의 초록 채널 비율과 1.7~1.933초 오디오 `volumedetect` 피크를 TS 프리뷰 엔벨로프와 비교한다. TS가 실제로 저장한 `ts-reencoded-*.fmproj`는 Rust `decode_project_file()`로 다시 읽고 렌더한다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/legacy-clip-defaults/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: 320×320 `#22C55E`/`#2563EB` PNG 2장 + 440 Hz 4초 WAV, 640×360@30·16:9·비디오 트랙 이미지 2클립(0–2/2–4초)·오디오 트랙 톤 2클립(0–2/2–4초), `autoCrossfade=false`. 레거시 raw JSON은 현대 기본값이 명시된 참조 프로젝트에서 클립 이펙트 키 8개를 지운 형태다(`legacy.project.json` sha256 `9ca80f82…e705d4`, 전/후 단계 동일).
  - 모델 수정 전(`pre-fix/model.json`): 디코드 결과 `blend/fit/colorPreset/transition/backgroundBlur/normalize/ducking=undefined`. 프리뷰 alpha·audio gain = **0.8571/0.5714/0.2857/0.1905/0.0952**(1.7/1.8/1.9/1.9333/1.9667초). `fit` 누락 9:16 컷팅 테스트는 참조 `["clip-lower","clip-top"]` 대비 **`["clip-top"]`**만 보였다. 잘못된 enum raw는 `blend="sparkle"`/`transition="spin"` 그대로 디코드되고 `transitionAlpha@1.9=0.2857`이었다.
  - 계약 테스트 수정 전(`pre-fix/contract-test.log`): **118 pass / 1 fail** — `E1: legacy clip effect enums normalize to preview/Rust defaults`가 `undefined !== "normal"`로 실패.
  - 실제 FFmpeg 수정 전(`pre-fix/ffmpeg.json`, `legacy-clip-defaults-legacy.mp4`): 레거시 raw를 Rust가 디코드하면 serde 기본값으로 전 테일 프레임 `exportOpacityRatio=1.000`(정상 그린 195.0), 참조 렌더와 `maxReferenceDelta=0.0`, `minExportOpacityRatio=1.000`, 오디오 테일 피크 델타 0 dB 유지 → **프리뷰 예측과 비교해 `maxVideoMismatch=0.9048`, `maxAudioMismatchDb=14.50 dB`** 불일치. TS가 저장한 `ts-reencoded-legacy.fmproj`는 네이티브 디코드 OK(`Normal/Contain/None/false`)+테일 1.0, `ts-reencoded-invalid.fmproj`는 네이티브 디코드 **거부**(`invalid-project: unknown variant 'sparkle', expected one of normal, screen, multiply, overlay, lighten`), `pass=true`(결함 재현).
  - 모델 수정 후(`post-fix/model.json`): 7개 필드가 `normal/contain/none/none, false,false,false`, 프리뷰 alpha·audio gain 전 샘플 **1.000**, 잘못된 enum raw도 기본값으로 clamp(`transitionAlpha@1.9=1.000`), `fit` 누락 컷팅도 참조와 같은 `["clip-lower","clip-top"]`·`fit=contain`.
  - 계약 테스트 수정 후(`post-fix/contract-test.log`): **119 pass / 0 fail**.
  - 실제 FFmpeg 수정 후(`post-fix/ffmpeg.json`, `legacy-clip-defaults-legacy.mp4`): 같은 레거시 raw 렌더의 테일 `exportOpacityRatio=1.000`, 참조 델타 0.0, `maxVideoMismatch=0.000`, `maxAudioMismatchDb=0.10 dB`, `minExportOpacityRatio=1.000`. `ts-reencoded-legacy.fmproj`·`ts-reencoded-invalid.fmproj` 모두 네이티브 디코드 OK(후자는 `Normal/Contain/None/false`로 clamp)이고 두 렌더의 테일 비율 1.0, `pass=true`(일치 확인). 두 단계 모두 640×360·30fps·H.264/libx264·`gpu=false`.
  - `comparison.json`에 전/후 모델·FFmpeg 요약과 주요 산출물 SHA256을 기록했고 `SHA256SUMS`로 모든 증거 파일을 검증했다.
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **175 passed / 0 failed**(`verification/npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`index-BGb6ScjQ.js` 498.96 kB / gzip 158.21 kB, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **46 passed / 0 failed / 24 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트 1건은 ignored). 별도로 `FULLMOON_LEGACY_PHASE=pre-fix|post-fix cargo test ... legacy_clip_defaults_ffmpeg_evidence -- --ignored` → 각각 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`).
  - `git diff --check` 통과. 테스트용 Vite/Chromium 서버는 사용하지 않았고, 실행한 Cargo·rustc·FFmpeg·ffprobe 잔여 프로세스 0개, 이번 run이 만든 scratch 디렉터리 정리 확인. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실제 FFmpeg 실측은 이미지 2클립+톤 2클립(640×360@30, 4초) 단일 레거시 문서와 그 TS 저장 파일이다. 레거시 필드가 실제로 어떤 조합으로 누락됐는지는 빌드 이력에 따라 다르며, 이번 수정은 7개 이펙트 필드의 누락·오문자열을 모두 같은 기본값으로 정규화한다.
  - 프리뷰 쪽 실측은 실제 브라우저 렌더가 아니라 TS 모델의 `transitionAlpha()`·`transformAt()`·`clipAudioGain()`·`visiblePreviewClipsAt()` 값과 실제 FFmpeg 렌더 픽셀/피크의 비교다. Chromium 픽셀 캡처나 UI 조작 E2E는 이번 범위가 아니다.
  - `clip.kind`·`assetId`·`name` 등 Rust serde 기본값이 있는 다른 클립 필드는 이번 이펙트 필드 결함 범위 밖이라 정규화를 추가하지 않았다.


### 실결함 수정: 레거시 크로마키 기본값이 TS 디코더와 Rust/FFmpeg에서 서로 달라 같은 파일의 키 알파가 어긋나던 문제 (2027-01-01)

- **원인**:
  - Rust `StudioChromaKey::default()`는 `similarity=0.25`, `blend=0.12`다. `StudioClip`/`StudioChromaKey`가 `#[serde(default)]`라 `"chromaKey":{"enabled":true,"color":"#00FF00"}`처럼 두 필드가 빠진 레거시 JSON을 네이티브 디코더와 `render_core()`가 읽으면 0.25/0.12가 채워진다.
  - 반면 TS `normalizeProject()`, `blankClip()`, `chromaKeyRamp()`의 NaN/누락 fallback은 0.28/0.08이었다. 같은 레거시 문서가 브라우저(mock) 코어에서는 0.28/0.08, 네이티브 로드/직접 FFmpeg 경로에서는 0.25/0.12로 디코드되어 키 알파가 달라지고, TS가 다시 저장한 `.fmproj`에는 0.28/0.08이 고정됐다.
  - `#C0FFC0` 고체 이미지를 키 `#00FF00`로 뺄 때 한계 거리 0.29535 기준 예상 알파는 0.28/0.08에서 **0.1918**, 0.25/0.12에서 **0.3779**로 약 **0.186** 차이다.
- **수정(TS 프로덕션 코드만 변경, Rust 프로덕션 무변경 + 계약/증거 테스트 추가)**:
  - `launcher/src/studio/chroma.ts`에 `CHROMA_KEY_DEFAULT_SIMILARITY=0.25`, `CHROMA_KEY_DEFAULT_BLEND=0.12`를 공용 상수로 선언하고 `chromaKeyRamp()`의 누락/NaN fallback에 사용한다.
  - `launcher/src/studio/model.ts`의 `blankClip()` 기본 블록과 `normalizeProject()`의 누락/NaN fallback을 같은 상수로 통일해 Rust `StudioChromaKey::default()`와 일치시킨다. 명시적으로 저장된 유효 similarity/blend 값은 그대로 보존한다.
  - 계약 테스트 `E3: legacy partial chroma-key blocks adopt the native FFmpeg defaults`를 추가하고 기존 크로마 정규화 기대값을 0.25/0.12로 갱신했다. 수정 전에는 부분 블록 디코드가 `0.28/0.08`을 내 1건 실패했고(`pre-fix/contract-test.log`), 수정 후 통과했다(`post-fix/contract-test.log`).
  - Rust ignored 증거 테스트 `chroma_key_legacy_defaults_ffmpeg_evidence`를 추가해 raw 레거시 JSON과 TS 정규화 JSON을 모두 `render_core()`로 실제 H.264 렌더한다. Rust 프로덕션 코드는 바꾸지 않았다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/chroma-legacy-defaults/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: 640×360 `#C0FFC0` PNG + 투명 PNG, 640×360@30·16:9·이미지 클립 1개(0~1초), `autoCrossfade=false`. 레거시 raw는 `chromaKey`에 `enabled/color`만 남긴 문서다. 실제 렌더는 640×360·30fps·H.264/libx264·`gpu=false`, opaque(크로마 OFF)·canvas(투명)·raw 레거시·TS 정규화 4종이며, 중앙 RGB에서 `P = α·opaque + (1−α)·canvas` 최소제곱으로 α를 역산했다.
  - 수정 전 TS 디코드(`pre-fix/model.json`): `similarity=0.28`, `blend=0.08`, 예상 프리뷰 알파 **0.19182**. 실제 FFmpeg에서 raw/네이티브 경로는 `chromakey=0x00FF00:0.2500:0.1200`으로 **α=0.38242**(중앙 RGB `[77,104,88]`), TS 정규화 경로는 `chromakey=0x00FF00:0.2800:0.0800`으로 **α=0.19602**(`[42,58,58]`), **차이 0.18639**. 예상 알파 대비 실측 오차는 TS 0.00421·Rust 기본 0.00454로 필터 수식이 맞고 기본값만 어긋났음을 확인했다.
  - 수정 후 TS 디코드(`post-fix/model.json`): `similarity=0.25`, `blend=0.12`, 예상 프리뷰 알파 **0.37788**. raw·TS 정규화 렌더 모두 `chromakey=0x00FF00:0.2500:0.1200`, 실측 **α=0.38242**(`[77,104,88]`), **차이 0.00000**, 프리뷰 예측 오차 0.00454. 두 단계 모두 `ffmpeg.json`의 `pass=true`(수정 전은 불일치 재현, 수정 후는 일치 확인).
  - 계약 테스트 수정 전 `node --experimental-strip-types --test --test-name-pattern='legacy partial chroma-key' scripts/studio-contract.test.ts` → **0 pass / 1 fail**(actual 0.28/0.08 vs expected 0.25/0.12), 수정 후 같은 명령 → **1 pass / 0 fail**.
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **176 passed / 0 failed**(`verification/npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`index-BP2bcjVe.js` 498.97 kB / gzip 158.23 kB, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **46 passed / 0 failed / 25 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트 1건은 ignored). 별도로 `FULLMOON_CHROMA_PHASE=pre-fix|post-fix cargo test --offline -j 2 chroma_key_legacy_defaults_ffmpeg_evidence -- --ignored` → 각각 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`).
  - `git diff --check` 통과. 테스트용 Vite/Chromium은 사용하지 않았고 실행한 Cargo·rustc·FFmpeg·ffprobe 잔여 프로세스 0개 확인. 이번 run의 scratch 디렉터리는 테스트 종료 시 정리됐다. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - FFmpeg 실측은 640×360 고체 `#C0FFC0` 이미지 1클립(1초)의 중앙 내부 픽셀 1개 조건이다. 텍스처·경계·3×3 이웃 평균·키 색상별 민감도와 4K 캔버스는 별도 실측하지 않았다.
  - 프리뷰 예측은 실제 Chromium 렌더 픽셀이 아니라 `chromaKeyMatrix()`/`CHROMA_SQUARE_TABLE`/`chromaKeyRamp()`를 고체 픽셀에 적용한 TS 수식 값이며, 실제 FFmpeg H.264 디코드 프레임의 알파와 비교했다. UI 조작 E2E는 이번 범위가 아니다.
  - 수정은 누락/NaN 크로마 필드의 기본값 정합성에 한정된다. 사용자가 명시적으로 저장한 0.28/0.08 등 유효 값은 의도대로 유지한다.


### 실결함 수정: 프레임 경계 밖 트림 인점이 프리뷰(영상 1프레임·오디오 위상)와 FFmpeg 내보내기에서 어긋나던 문제 (2027-01-01)

- **원인**:
  - Rust `align_source_start_to_frame()`는 비디오 에셋을 쓰는 미디어 클립의 인점을 30fps 기준 ceil 프레임 경계로 올린 뒤 `-ss`용 0.1ms 가드만 뺀 값을 사용한다. FFmpeg 정확 탐색은 요청 시각 이상의 첫 프레임(PTS ≥ 요청)에서 시작하므로, `sourceStart=0.05`인 30fps 클립은 프레임 2(0.066667s, `-ss 0.0665667`)부터 내보낸다.
  - 반면 수정 전 TS `previewSourceTarget()`과 `PreviewAudio`는 원본 `clip.sourceStart=0.05`를 그대로 썼다. Chromium `<video>`는 `currentTime` 이하의 마지막 프레임을 보여줘 프레임 1(0.033333s)에 멈췄고, `<audio>`는 0.05s에서 시작했다. Inspector의 `원본 시작` 0.05초 스텝이나 프레임 경계 밖 플레이헤드에서 분할하면 프리뷰와 내보내기가 영상 1프레임·오디오 약 16.5ms 어긋났다.
  - `normalizeProject()`가 에셋 `fps`를 정수로 반올림해 29.97/23.976 같은 NTSC 프레임레이트를 30/24로 바꾸는 문제도 있었다. 그러면 TS 프리뷰의 ceil 그리드가 Rust/FFmpeg의 실제 fps 그리드와 달라진다.
- **수정(TS/UI 프로덕션 코드만 변경, Rust 프로덕션 무변경 + 계약/증거 테스트 추가)**:
  - `launcher/src/studio/model.ts`에 Rust와 같은 ceil 그리드의 `alignSourceStartToFrame()`과 비디오 미디어 클립에만 적용하는 `previewClipSourceStart()`를 추가했다. `previewSourceTarget()`은 이 정렬된 인점에서 시작하고 기존 프리즈 전용 마지막 프레임 clamp는 유지한다. 오디오·이미지 클립은 원래 `sourceStart`를 보존한다.
  - Chromium은 미디어 `currentTime`을 마이크로초 단위로 자르고 그 이하 마지막 프레임을 표시하므로, 정확히 `2/30=66666.67µs`로 시크하면 66666µs가 되어 프레임 1이 보인다. `previewSeekTime()`은 목표 프레임 안쪽으로 1.5µs만 더해(`previewSeekTime(2/30)=0.066668`) 프레임 2를 표시하게 한다.
  - `launcher/src/screens/StudioPreview.tsx`의 영상 시크는 `previewSeekTime(decision.syncTarget)`을, `PreviewAudio`는 `previewClipSourceStart(clip, asset) + sourceAt`을 사용하도록 바꾸고 `asset` 메타데이터를 전달한다.
  - `normalizeProject()`는 에셋 `fps`의 소수 값을 보존해 29.97/23.976에서도 Rust 그리드와 일치시킨다. 계약 테스트 `E3: off-grid trim in-point aligns preview video/audio with the FFmpeg export frame grid`와 Rust ignored 증거 테스트 `trim_frame_align_ffmpeg_evidence`를 추가했다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/trim-frame-align/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: 480×270@30·2초 H.264 lossless 영상. 각 프레임 luma를 `Y=16+3*N`으로 번호화했고(프레임 1 RGB `[3,3,3]`, 프레임 2 `[7,7,7]`), 원본 0.5초에 1kHz 톤 버스트를 넣었다. 프로젝트는 640×360@30, 클립 1개 `sourceStart=0.05`, duration 1초이며 headless Chromium 160.0.8195.19로 실제 Vite Studio UI를 조작해 `<video>`/`<audio>` 상태를 읽었다.
  - 수정 전(`pre-fix/browser.json`, `pre-fix/ffmpeg.json`): 브라우저 `<video>` `currentTime=0.05`·RGB `[3,3,3]` → **프레임 1 표시**, `<audio>` `currentTime=0.05`. 실제 FFmpeg `render_core()` 렌더는 `plannedInputSeekSec=0.0665667`, 첫 프레임 `[2,3,4,5]`, 톤 시작 `0.43354s`였고 프리뷰 예상 톤 `0.45s`와 비교해 **프레임 델타 −1**, **오디오 위상 +0.01646s**였다(`ffmpeg.json pass=true`는 불일치 재현 확인).
  - 수정 후(`post-fix/browser.json`, `post-fix/ffmpeg.json`): 브라우저 `<video>` `currentTime=0.066668`·RGB `[7,7,7]` → **프레임 2 표시**, `<audio>` `currentTime=0.066666`, 오류 0. FFmpeg도 첫 프레임 `[2,3,4,5]`, 톤 `0.43354s`로 동일했고 TS 모델 예상 톤 `0.43333s`와 **프레임 델타 0**, **오디오 위상 −0.000208s**, `modelAlignedWithExport=true`, `pass=true`였다.
  - 계약 테스트는 수정 전 `node --experimental-strip-types --test --test-name-pattern='off-grid trim in-point' scripts/studio-contract.test.ts` → **0 pass / 1 fail**(`alignSourceStartToFrame` 미존재), 수정 후 같은 명령 → **1 pass / 0 fail**. Rust 증거 테스트는 `FULLMOON_TRIM_FRAME_PHASE=pre-fix|post-fix`로 각각 실제 FFmpeg 렌더 후 **1 passed / 0 failed**.
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0, Chromium 160.0.8195.19; `verification/environment.txt`):
  - `npm test` → **177 passed / 0 failed**(`verification/npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`index-Dm2WuabF.js` 499.39 kB / gzip 158.35 kB, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **46 passed / 0 failed / 26 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트 1건은 ignored). 별도로 `FULLMOON_TRIM_FRAME_PHASE=pre-fix|post-fix cargo test --offline -j 2 trim_frame_align_ffmpeg_evidence -- --ignored` → 각각 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`).
  - `git diff --check` 통과. 테스트용 Vite는 lane 전용 포트 5957에서 실행 후 스크립트 트랩으로 종료했고 headless Chromium도 즉시 종료되어 잔여 프로세스 0개·포트 닫힘을 확인했다. 실행한 Cargo·rustc·FFmpeg·ffprobe 잔여 프로세스도 0개이며 scratch 디렉터리는 테스트 종료 시 정리됐다. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실제 실측은 640×360@30 단일 클립의 정지 스크럽 1조건이며 Chromium 160과 FFmpeg 7.1.5에 한정된다. 재생 중 연속 시크·속도 변경·역재생·다중 트랙 조합과 23.976/29.97의 실제 FFmpeg 렌더는 별도 실측하지 않았다(소수 fps 보존은 계약 테스트로 검증).
  - 프리뷰 오디오는 같은 ceil 그리드에서 시작하지만 컨테이너/시크 양자화로 실측 톤 위상차가 −0.208ms 남는다(허용치 3ms). 샘플 단위 완전 일치는 아니다.
  - 프로젝트 출력 fps 그리드나 타임라인 썸네일 생성 방식은 바꾸지 않았다. 수정 범위는 클립 인점의 프리뷰 정렬, Chromium 마이크로초 시크 보정, 에셋 소수 fps 보존이다.

### 실결함 수정: 로컬 MP4 내보내기 프리셋이 프로젝트 해상도·fps·비율 대신 1080p60 16:9로 강제 변환하던 문제 (2027-01-01)

- **원인**:
  - `EXPORT_PRESETS`의 `local` 항목이 `1920×1080 · 60fps · 16:9`로 고정돼 있었고, `presetToRenderRequest()`가 클론한 프로젝트의 `width/height/fps/aspect`를 그 값으로 덮어썼다. `ExportDialog`의 해상도/fps 표시도 같은 고정 테이블 값을 읽었다.
  - UI 문구(`studio.presetLocalDesc`: "현재 프로젝트 설정으로 고화질 MP4를 만들어요.")와 달리 1080×1920@30 9:16 프로젝트에서 "로컬 MP4"를 내보내면 TS 요청과 실제 FFmpeg 출력이 1920×1080@60 16:9가 되어, 9:16 프리뷰와 내보내기 구도가 어긋났다.
- **수정(TS/UI 프로덕션만 변경, Rust 프로덕션 무변경 + ignored FFmpeg 증거 테스트 추가)**:
  - `launcher/src/studio/model.ts`에 `resolveExportPreset(project, presetId)`를 추가했다. `local`만 프로젝트의 `width/height/fps/aspect`를 상속한 새 프리셋 객체를 돌려주고, YouTube 1080p/4K·Shorts·Discord·Clip SNS 프리셋은 기존 고정 규격을 그대로 유지한다. `EXPORT_PRESETS` 테이블은 변형하지 않는다.
  - `presetToRenderRequest()`가 이 해석 결과를 쓰도록 바꿔 `StudioRenderRequest`의 `width/height/fps`와 `project.*`가 같은 프로젝트 설정으로 채워지게 했다. `local`은 `backgroundBlur` 강제 적용이 없다(기존과 동일).
  - `ExportDialog`(`launcher/src/screens/ClipStudio.tsx`)가 표시용 해상도/fps/비율도 `resolveExportPreset(project, presetId)`로 계산해, 다이얼로그에 보이는 값과 실제 요청·출력이 일치한다.
  - 계약 테스트 `E4: local export preset inherits the live project resolution, fps and aspect`와 Rust ignored 증거 테스트 `local_preset_project_settings_ffmpeg_evidence`를 추가했다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/local-preset-project-settings/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처는 1080×1920@30 2초 H.264+AAC(`testsrc2`+`sine`), 프로젝트는 1080×1920·30fps·9:16에 1초 미디어 클립 1개다. `make-request.mjs`가 실제 TS `presetToRenderRequest(project, "local", undefined, dest)`로 요청을 만들고, Rust가 그 JSON을 `StudioRenderRequest`로 역직렬화해 `render_core()`로 실제 FFmpeg 렌더를 수행한다.
  - 수정 전(`pre-fix/model.json`, `pre-fix/ffmpeg.json`): 라이브 프로젝트 **1080×1920@30 9:16** → TS 요청 **1920×1080@60 16:9**(`requestMatchesLiveProject=false`) → 실제 FFmpeg 출력 **1920×1080 · r_frame_rate=60/1 · avg_frame_rate=60/1 · DAR=16:9 · libx264 · 190,099 bytes**(`outputMatchesLiveProject=false`; `pass=true`는 불일치 재현 확인).
  - 수정 후(`post-fix/model.json`, `post-fix/ffmpeg.json`): TS 요청 **1080×1920@30 9:16**, 실제 FFmpeg 출력 **1080×1920 · r_frame_rate=30/1 · avg_frame_rate=30/1 · DAR=9:16 · libx264 · 529,826 bytes**(`requestMatchesLiveProject=true`, `outputMatchesRequest=true`, `outputMatchesLiveProject=true`, `pass=true`).
  - 계약 테스트는 수정 전 `node --experimental-strip-types --test --test-name-pattern='local export preset inherits' scripts/studio-contract.test.ts` → **0 pass / 1 fail**(`model.resolveExportPreset is not a function`), 수정 후 같은 명령 → **1 pass / 0 fail**(`post-fix/contract-test.log`). 같은 테스트에서 기존 고정 프리셋(YouTube 1080p60·Shorts 9:16·Discord 8MB) 규격 유지와 원본 프로젝트 비변형도 확인한다.
  - Rust 증거 테스트는 `FULLMOON_LOCAL_PRESET_PHASE=pre-fix|post-fix cargo test --offline -j 2 local_preset_project_settings_ffmpeg_evidence -- --ignored`로 각각 실제 FFmpeg 렌더 후 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`).
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **178 passed / 0 failed**(`verification/npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`index-YVqd0ImV.js` 499.49 kB / gzip 158.39 kB, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **46 passed / 0 failed / 27 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트 1건은 ignored).
  - `git diff --check` 통과. 테스트용 Vite/Chromium은 기동하지 않았고 Cargo·rustc·FFmpeg·ffprobe 잔여 프로세스도 0개다. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실측은 1080×1920@30 9:16 프로젝트 1조건(1초 클립, H.264)이며 FFmpeg 7.1.5에 한정된다. 임의 해상도·fps(예: 29.97, 4:3, 1:1)나 4K/장시간 로컬 내보내기, HEVC/AV1 코덱의 로컬 프리셋 실렌더는 별도로 실측하지 않았다(고정 프리셋 회귀는 계약 테스트로만 확인).
  - 브라우저 UI에서 ExportDialog를 열어 해상도 표시를 읽는 E2E는 수행하지 않았고, 다이얼로그 표시값과 요청의 연결은 계약 테스트(`const preset = resolveExportPreset(project, presetId);` 포함)로 검증했다.
  - 프로젝트 파일이 수동 편집돼 `width/height`가 홀수이거나 320 미만·7680 초과, `fps`가 15~60 밖인 경우 `local` 프리셋은 프로젝트 값을 그대로 보내므로 Rust `render_core()`가 기존 검증 오류로 거부한다(값 보정은 이번 수정 범위 밖).

### 실결함 수정: 무음 클립 라이브러리 소스가 프리뷰에서 음악 베드를 거짓 더킹하던 문제 (2027-01-01)

- **원인**:
  - 클립 라이브러리 인덱스의 `Clip`에는 오디오 스트림 메타데이터가 없다. 고급 편집 진입 시 `createProjectFromClip()`이 소스 자산을 `hasAudio: true`로 하드코딩하므로, 오디오가 전혀 없는 OBS/게임 클립도 프리뷰 믹스에서 "보이스"로 취급됐다. 같은 시각에 Auto ducking 음악 베드가 있으면 `audioMixAt()`이 베드 게인을 **0.28**로 떨어뜨리고 `PreviewStage`는 무음 비디오용 `<audio>`까지 마운트했다.
  - 반대로 네이티브 내보내기 `resolve_project_media()`는 `probe_media()`로 파일을 다시 조사해 `has_audio=false`를 얻고, `build_audio_node()`/오디오 트랙 루프에서 그 입력을 아예 건너뛴다. 즉 프리뷰는 베드를 더킹하고 FFmpeg 출력은 더킹하지 않는 불일치가 발생했다.
  - `StudioPreview`의 기존 `studio_peaks` 호출은 이미 같은 파일을 ffprobe하고, 무음이면 `{buckets: [], channels: 0, peak: 0}`을 돌려주지만, 그 결과를 `asset.hasAudio` 판정에 반영하지 않았다.
- **수정(TS/UI 프로덕션만 변경, Rust 프로덕션 로직 무변경 + ignored FFmpeg 증거 테스트 추가)**:
  - `launcher/src/studio/model.ts`: `audioProbeHasStream(result)`와 `applySilentAssetAudio(assets, silent)`를 추가했다. 전자는 `channels === 0 && buckets.length === 0`일 때만 `false`(스트림 없음), `channels > 0`일 때 `true`, 불완전/MockCore 페이로드에서는 `null`(선언값 보수 유지)을 돌려준다. 후자는 `hasAudio:false, channels:0` 오버레이 맵을 만들며 저장 프로젝트의 자산 객체는 변경하지 않는다.
  - `launcher/src/screens/StudioPreview.tsx`: 기존 `studio_peaks` 응답을 `audioProbeHasStream()`으로 판정해 `silentAssets`와 `previewSilenceCache`(재마운트 시 `previewPeakCache` 히트로 무음 판정을 잃지 않도록)에 기록하고, `effectiveAssets`를 `audioMixAt()`, `projectHasAudio()`, `AudioMeter`, `PreviewStage`(`<audio>` 마운트 포함)에 전달한다. 추가 ffprobe 호출은 없다. 선택한 무음 자산은 프리뷰 믹스/미터에서 빠지고 더킹 판정에서도 제외된다.
  - `launcher/scripts/studio-contract.test.ts`: `E3: silent clip-library source does not duck the preview mix after studio_peaks` 계약 테스트를 추가했다. 프로브 페이로드 판정, 원본 자산 비변형, 무음 소스 제외·베드 게인 0.28→1.0, 실제 오디오 스트림 유지, `StudioPreview` 배선 문자열을 검증한다.
  - `launcher/src-tauri/src/studio.rs`: `clip_source_silent_ducking_ffmpeg_evidence`(ignored) 추가. TS가 실제 `createProjectFromClip()`+`presetToRenderRequest()`로 만든 요청을 Rust가 역직렬화하고, 실제 `probe_media()`/`peaks_for()`와 `render_core()` FFmpeg 렌더로 베드 구간 피크를 측정해 TS 프리뷰 계약과 대조한다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/clip-source-silent-ducking/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: `silent-clip.mp4`(320×320@30 2초 H.264, 오디오 스트림 0개, `-an`)와 `tone-bed.wav`(48 kHz stereo 2초 440 Hz, 피크 0.3). 프로젝트는 `createProjectFromClip("silent-clip")` 뒤 베드 자산+오디오 트랙 클립(`ducking:true, normalize:false, volume:1`), 캔버스는 4코어 부하를 줄이기 위해 640×360@30으로 낮췄다(오디오 라우팅과 무관).
  - 수정 전 TS(`pre-fix/model.json`): 소스 자산 `hasAudio:true` → 프리뷰 믹스에 소스 게인 1과 베드 **0.28**이 함께 존재(`rawPhantomDuck=true`), 리컨사일 API 없음.
  - 수정 전 계약 테스트(`pre-fix/contract-test.log`): `node --experimental-strip-types --test --test-name-pattern='silent clip-library source' scripts/studio-contract.test.ts` → **0 passed / 1 failed**(`model.audioProbeHasStream is not a function`). 수정 후 같은 명령 → **1 passed / 0 failed**(`post-fix/contract-test.log`).
  - 실제 FFmpeg(`pre-fix/ffmpeg.json`, `post-fix/ffmpeg.json`): 두 phase 모두 `probe_media.hasAudio=false`, `peaks_for` = `buckets:[], channels:0, peak:0.0`, 필터그래프에 무음 입력 `[0:a]` **0회**, 베드 `[1:a]` **1회**, `volume=0.2800:enable='` 더킹 **0회**로 렌더됐다. 0.5초 구간 베드 피크는 **0.305403 (-10.30 dB)**로 unity(0.3)와 일치하며, 더킹됐다면 약 **0.084**였을 값과 명확히 구분된다. 렌더 출력은 640×360@30 H.264 2.0초·**199,170 bytes**(양 phase 동일).
  - 수정 후 TS(`post-fix/model.json`): `audioProbeHasStream({buckets:[],channels:0})=false` → `applySilentAssetAudio`가 소스 자산을 `hasAudio:false, channels:0`으로 오버레이(저장 자산은 `hasAudio:true` 유지) → 프리뷰 베드 게인 **1.0**, 소스 믹스 항목 없음(`reconciledUnducks=true`, `reconciledRemovesVoice=true`), FFmpeg 출력과 일치한다.
  - Rust 증거 테스트는 `FULLMOON_SILENT_DUCK_PHASE=pre-fix|post-fix cargo test --offline -j 2 clip_source_silent_ducking_ffmpeg_evidence -- --ignored`로 각각 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`). pre-fix는 "프리뷰 0.28 더킹 vs FFmpeg unity" 불일치를 재현하고, post-fix는 "프리뷰 unity vs FFmpeg unity" 일치를 확인한다.
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **179 passed / 0 failed**(`verification/npm-test.log`).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`index-DxSS0KMF.js` **500.02 kB / gzip 158.60 kB**, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **46 passed / 0 failed / 28 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트 1건은 ignored).
  - `git diff --check` 통과. 테스트용 Vite/Chromium은 기동하지 않았고 Cargo·rustc·FFmpeg·ffprobe 잔여 프로세스도 0개다. `release/client-1231-rc`·메인 저장소·타 레인·Opus·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실측은 2초 합성 무음 H.264 + 440 Hz 스테레오 베드 1조건(640×360@30)이며 실제 OBS 리플레이 파일·5.1/7.1·HE-AAC·장시간 타임라인·다중 무음 보이스는 별도로 측정하지 않았다.
  - 오디오 믹스 일치 실측이며 픽셀 비교는 이번 수정의 대상이 아니다. 브라우저 UI에서 고급 편집 버튼을 눌러 미터를 읽는 E2E는 수행하지 않았고, 모델 계약 테스트와 `StudioPreview` 배선 단언, 실제 TS 빌드 요청을 사용한 Rust FFmpeg 렌더로 검증했다.
  - 수정은 추가 ffprobe 호출을 만들지 않고 기존 `studio_peaks` 응답을 재사용한다. 이 응답이 도착하기 전(또는 IPC가 실패한 경우)에는 보수적으로 선언된 `hasAudio:true`가 유지되므로 짧은 순간 기존 더킹이 보일 수 있다. MockCore/불완전 페이로드는 무음 판정을 하지 않는다.

### 실결함 수정: 엔드 트림·인스펙터 길이 입력이 미래 키프레임을 절단점으로 clamp해 남은 애니메이션과 컷 프레임 값을 바꾸던 문제 (2027-01-01)

- **원인**:
  - `trimClip(project, clipId, "end", t)`와 인스펙터의 길이 입력(`updateClip(project, clipId, { duration })`)은 `clip.duration`만 줄이고 `clip.keyframes`를 절단점 기준으로 다시 만들지 않았다. 이어서 `normalizeProject()`가 모든 키프레임 `at`을 새 `duration`으로 clamp하고 같은 시각의 키프레임을 나중 값으로 덮어쓴다.
  - 4초 클립(linear `0s=0.3 → 2s=0.9 → 4s=0.3`)을 3초로 엔드 트림하면 4초 키프레임이 3초로 clamp돼 `2s..4s` 구간이 `2s..3s`로 압축됐다. 트림 **전** 2.5초 프레임은 scale 0.75, 3.0초는 0.60이었는데 트림 **후**에는 0.60과 0.30이 돼 남아 있던 구간 전체의 애니메이션이 달라졌다. 프리뷰 `transformAt()`과 FFmpeg `keyframe_value_expr()`가 같은 키프레임 목록을 쓰므로 내보내기도 같은 왜곡 곡선을 렌더했다.
  - 정확히 기존 키프레임 위(2초)를 자르면 더 심각했다. 4초 키프레임이 2초로 clamp되며 normalize의 동시각 dedupe가 **먼저 있던 0.9 키프레임(`k1`)을 나중 0.3 키프레임(`k2`)으로 덮어써** 컷 프레임 값이 0.9 → 0.3으로 바뀌고 id까지 바뀌었다.
  - 직전 `kf-head-trim` 수정에서 "엔드 트림은 기존 normalizeProject()의 duration clamp 동작을 그대로 둔다"고 기록한 한계가 정확히 이 결함이다.
- **수정(`launcher/src/studio/model.ts` + 계약 테스트 + Rust ignored 증거 테스트; Rust 프로덕션 코드 무변경)**:
  - `remapEndKeyframes(keyframes, duration)`를 추가했다. 새 `duration`에 정확히 있는 키프레임(1 ms 허용오차)은 값·id·easing을 보존한 채 경계에 두고 그 뒤만 버린다. 키프레임 사이를 자르면 `findKeyframeAt()`/`sampleKeyframeAt()`으로 절단점 값을 샘플링하고 구간의 outgoing easing을 유지한 새 경계 키프레임을 `at = duration`에 만든다. 그래야 `normalizeProject()`의 clamp가 더 이상 곡선을 압축하지 않는다. 키프레임 없음·이미 duration 이내·엔드 **확장** 시에는 목록을 건드리지 않아, 삭제된 꼬리 키프레임이 확장으로 되살아나거나 불필요한 경계 키가 생기지 않는다.
  - `trimClip(..., "end", ...)`는 `syncClipSpanToDuration()` 뒤에 `remapEndKeyframes()`를 호출한다. `updateClip()`의 duration 패치는 이전 duration과 키프레임 목록을 patch 적용 전에 캡처해, 키프레임을 명시적으로 교체하지 않았고 실제 duration이 바뀐 경우에만 같은 remap을 적용한다. 같은 duration을 다시 적용하는 no-op(그리고 `syncClipSpanToDuration()`이 duration을 되돌린 경우)은 곡선을 재작성하지 않는다.
  - 계약 테스트 `E3: end trimming a keyframed clip preserves the curve and cut-frame value`를 추가하고, 기존 헤드 트림 테스트 끝의 낡은 엔드 트림 clamp 기대를 제거했다. 선형 구간 전 구간(0~3초)의 scale·posX 일치, 정확한 키프레임 경계(id·값 보존), ease-in-out 절단점 샘플(0.6)과 easing 유지, 인스펙터 `duration` 입력 동치, 동일 duration 재적용 no-op, 엔드 확장 시 키프레임 유지를 단언한다.
  - 실제 FFmpeg 증거 테스트 `keyframe_end_trim_parity_evidence`(ignored)를 추가했다. TS 모델이 생성한 `reference.project.json`과 `trimmed.project.json`을 `render_core()`로 각각 H.264/libx264 렌더하고, 같은 타임라인 프레임(2.0/2.2/2.5/2.8/2.9667초)의 초록 사각형 bounding box와 컨테이너 길이를 비교한다. 공용 테스트 헬퍼 `rgb_frame_from_mp4()`의 디코드에도 `-threads 2 -filter_threads 1`을 지정해 저스레드 정책을 따랐다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/kf-end-trim/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: 320×320 단색 `#22C55E` PNG(`fixtures/keyframe-square.png`), 640×360@30·16:9·4초 이미지 클립 1개, linear 키프레임 `0s=0.3 / 2s=0.9 / 4s=0.3`, `youtube-1080p60` 프리셋 요청을 640×360@30·3,500 kbps로 스케일다운한 실제 `render_core()` 렌더.
  - 모델 수정 전(`pre-fix/model.json`): 엔드 트림 키프레임 `[k0@0=0.3, k1@2=0.9, k2@3=0.3]`. 샘플 scale은 2.2초 **0.78**(참조 0.84), 2.5초 **0.60**(0.75), 2.8초 **0.42**(0.66), 3.0초 **0.30**(0.60)로 `maxTrimVsReferenceScaleDelta=0.3`. 2초 경계 트림은 `[k0@0=0.3, k2@2=0.3]`로 `k1`을 잃고 컷 값이 0.9 → 0.3. ease-in-out 절단점도 0.6 → 0.3. 인스펙터 `updateClip({duration:3})`도 동일하게 왜곡됐다.
  - 모델 수정 후(`post-fix/model.json`): 엔드 트림 키프레임 `[k0@0=0.3, k1@2=0.9, <신규>@3=0.6]`(경계 easing linear, id `k0`·`k1` 보존). 샘플 scale 2.0~3.0초 전부 참조와 동일(0.90/0.84/0.75/0.66/0.63/0.61/0.60), `maxTrimVsReferenceScaleDelta=0`·`trimmedMatchesInspector=true`. 2초 경계 트림은 `[k0@0=0.3, k1@2=0.9]`로 값·id 보존. ease-in-out 절단점 0.6 일치, 경계 easing `ease-in-out` 유지, 부분 구간 중간 최대 편차 0.0576(아래 한계 참조). 엔드 확장 시 키프레임 목록 불변.
  - 계약 테스트 수정 전(`pre-fix/contract-test.log`): `node --experimental-strip-types --test --test-name-pattern='end trimming a keyframed clip' scripts/studio-contract.test.ts` → **0 passed / 1 failed**(기대 `[0.3,0.9,0.6]` vs 실제 `[0.3,0.9,0.3]`). 수정 후 같은 명령 → **1 passed / 0 failed**, 관련 인스펙터 duration 테스트 포함 실행(`post-fix/contract-test.log`) → **2 passed / 0 failed**.
  - 실제 FFmpeg 수정 전(`pre-fix/ffmpeg.json`, `kf-end-trim-pre-fix.mp4`, `kf-end-trim-reference.mp4`): 초록 박스 폭이 참조 **323 / 302 / 268 / 237 / 220 px**(2.0/2.2/2.5/2.8/2.9667초)인데 엔드 트림은 **323 / 280 / 216 / 150 / 114 px**로 가속 수축했다. `maxWidthDeltaPx=106`, `maxHeightDeltaPx=103`, `referenceWidthSpanPx=103` vs `trimmedWidthSpanPx=209`, `pass=true`(불일치 재현). 두 출력 길이는 참조 4.0초·트림 3.0초, 640×360@30·`libx264`·gpu=false·ffprobe `h264` 1스트림, 크기 26,257 / 21,082 bytes다.
  - 실제 FFmpeg 수정 후(`post-fix/ffmpeg.json`, `kf-end-trim-post-fix.mp4`, `kf-end-trim-reference.mp4`): 참조·트림 모두 **323 / 302 / 268 / 237 / 220 px**로 프레임별 완전 일치(`maxWidthDeltaPx=0`, `maxHeightDeltaPx=0`, `referenceWidthSpanPx=103`, `trimmedWidthSpanPx=103`, `pass=true`). 길이 4.0초/3.0초, 크기 26,257 / 20,636 bytes.
  - Rust 증거 테스트는 `FULLMOON_KF_END_TRIM_PHASE=pre-fix|post-fix cargo test --offline -j 2 keyframe_end_trim_parity_evidence -- --ignored`로 각각 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`). pre-fix는 "같은 타임라인 프레임의 참조 vs 트림 106 px 불일치"를 재현하고, post-fix는 5프레임 전부 0 px 일치를 확인한다.
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **180 passed / 0 failed**(`verification/npm-test.log`, 직전 179건 + 신규 계약 테스트 1건).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`index-R3UfwwgH.js` **500.62 kB / gzip 158.76 kB**, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **46 passed / 0 failed / 29 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트 1건은 ignored, 직전 28 ignored + 신규 1건).
  - `git diff --check` 통과. 테스트용 Vite/Chromium은 기동하지 않았고 Cargo·rustc·FFmpeg·ffprobe 잔여 프로세스 0개, scratch 디렉터리 정리 확인. `release/client-1231-rc`·메인 저장소·타 레인·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - linear 구간은 절단 후에도 전 구간 수학적으로 동일하다. 반면 ease-in-out 구간 중간을 자르면 부분 smoothstep을 키프레임 두 개(easing은 `linear`/`ease-in-out`만 존재)로 정확히 표현할 수 없어, 새 경계 키프레임에 절단점 값과 같은 easing 종류를 넣되 중간 곡선은 원래 부분 곡선과 약간 달라진다(본 실측 최대 0.0576, 이전 clamp는 0.3264). 절단점·양 끝값은 정확하다. 스키마에 추가 easing을 도입하지 않는 한 해결되지 않는다.
  - 실제 FFmpeg 픽셀 실측은 `scale` 키프레임 축(정사각 이미지 bounding box)과 linear 곡선, 2.0~2.9667초 5프레임이다. `posX/posY/rotation/opacity`와 ease-in-out 곡선은 같은 `remapEndKeyframes()`/`sampleKeyframeAt()` 경로를 쓰지만 각 축·easing을 개별 FFmpeg 렌더로 실측하지는 않았고 TS 모델 계약 테스트로 검증했다.
  - UI에서 트림 핸들을 마우스로 드래그하거나 인스펙터 숫자 입력을 타이핑하는 E2E가 아니라 실제 TS `trimClip()`·`updateClip()` 함수 호출과 그 결과 프로젝트의 실제 FFmpeg 렌더다. 미디어 클립의 sourceSpan/freeze 결합 엔드 트림은 기존 `inspector duration edits keep source span and freeze consistent` 계약 테스트로 함께 확인했다.

### 실결함 수정: 키프레임 추가가 클립 페이드/전환 opacity를 키프레임에 baking하던 문제 (2027-01-01)

- **원인**:
  - `addKeyframeAt(project, clipId, at)`가 새 키프레임 값을 `transformAt(clip, local)`에서 샘플링했다. `transformAt()`은 키프레임 곡선 opacity에 clip-level `transitionAlpha()`(명시적 `fadeIn`/`fadeOut`, overlap auto-crossfade, one-click `transitionDuration`)를 곱해 반환한다. 따라서 빈 키프레임 배열에서 0.5초에 키를 추가하면 4초 클립(`opacity=1`, `fadeIn=1`, `fadeOut=1`)의 중간 키프레임 opacity가 **0.5**로 저장됐고, 이후 `transformAt()`과 Rust FFmpeg `clip_fades()`가 같은 페이드를 다시 곱해 1초 프레임 opacity가 0.5가 아니라 0.25가 됐다.
  - 기존 키프레임 곡선이 있을 때도 `addKeyframeAt()`이 `transformAt()`을 재사용해 같은 페이드를 baking했고, `makeKeyframe()` 기본 `ease-in-out`이 구간의 `linear` easing을 덮어써 키를 추가하기만 해도 곡선 모양이 바뀌었다. 빈 배열 경로의 중간 키도 `transformAt()`을 사용했다.
- **수정(TS 프로덕션 코드만 변경, Rust 프로덕션 무변경 + 계약/증거 테스트 추가)**:
  - `launcher/src/studio/model.ts`의 `addKeyframeAt()`이 클립 기본 transform(`posX/posY/scale/rotation/opacity`)을 직접 사용하고, 기존 키프레임이 있으면 이미 fade/transition을 제외한 `sampleKeyframeAt()` 결과를 사용하도록 바꿨다. `sampleKeyframeAt()`의 outgoing easing을 새 키프레임에 복사해 선형 구간 중간에 키를 넣어도 구간이 ease-in-out으로 바뀌지 않는다. 중복 시각 no-op·잠금·비유한 시각 거부 계약은 유지했다.
  - `launcher/scripts/studio-contract.test.ts`에 `E3: adding a keyframe does not bake clip fades or transitions into its opacity`를 추가했다. 빈 키프레임 + fadeIn/fadeOut, 기존 선형 키프레임 곡선 + fade, transition/auto-crossfade 조합에서 키 추가 전후 `transformAt()` opacity 곡선이 일치하고 새 키프레임 opacity가 fade-free인지 검증한다.
  - `launcher/src-tauri/src/studio.rs`에 ignored 실제 FFmpeg 증거 테스트 `keyframe_add_fade_parity_evidence`와 `mean_green_in_rect()`를 추가했다. TS 모델이 만든 no-keyframe 참조 프로젝트와 `addKeyframeAt(..., 0.5)` 적용 프로젝트를 `render_core()`로 640×360@30 H.264 렌더한 뒤 0.5/1.0/2.0/3.5초 프레임의 초록 채널 평균을 비교한다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/kf-add-fade/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: 320×320 단색 `#22C55E` PNG 1개. 프로젝트는 640×360@30, 4초 이미지 클립 1개, `opacity=1`, `fadeIn=1`, `fadeOut=1`, 키프레임 없음. `addKeyframeAt(..., 0.5)` 결과를 실제 TS `transformAt()`과 Rust `render_core()` FFmpeg 렌더로 실측했다.
  - 모델 수정 전(`pre-fix/model.json`): `addKeyframeAt(..., 0.5)` 후 키프레임 `[{at:0,opacity:1},{at:0.5,opacity:0.5},{at:4,opacity:1}]`. opacity 곡선은 0.25초 **0.1875**(참조 0.25), 0.5초 **0.25**(0.5), 0.75초 **0.380466**(0.75), 1초 **0.527697**(1), 2초 **0.696793**(1), 3초 **0.900875**(1)로 이중 적용됐다(`maxOpacityDelta=0.472303`). 기존 키프레임 곡선 경우 새 키 opacity가 **0.2375**(fade-free 0.475)로 저장되고 `easing`이 `linear`→`ease-in-out`으로 바뀌었으며 `maxOpacityDelta=0.270262`. transition/auto-crossfade 경우 `maxOpacityDelta=0.377843`.
  - 계약 테스트 수정 전(`pre-fix/contract-test.log`): `node --experimental-strip-types --test --test-name-pattern='adding a keyframe does not bake clip fades' scripts/studio-contract.test.ts` → **0 passed / 1 failed** (`new keyframes must store the clip/keyframe opacity without the fade envelope`). 수정 후 같은 명령(`post-fix/contract-test.log`) → **1 passed / 0 failed**.
  - 실제 FFmpeg 수정 전(`pre-fix/ffmpeg.json`, `kf-add-fade-pre-fix.mp4`, `kf-add-fade-reference.mp4`): 0.5/1.0/2.0/3.5초 초록 채널 평균이 참조 **102/196/196/102**인데 added는 **57/107/140/100**으로 `maxGreenDelta=89.0`(0.5초 45, 1초 89, 2초 56). 두 출력 모두 4.0초, 640×360@30, `h264`, 크기 참조 20,152 bytes / added 26,565 bytes, `pass=true`(불일치 재현).
  - 실제 FFmpeg 수정 후(`post-fix/ffmpeg.json`, `kf-add-fade-post-fix.mp4`, `kf-add-fade-reference.mp4`): 참조·added 모두 **102/196/196/102**로 `maxGreenDelta=0.0`, `referenceGreenSpan=94.0`, `addedGreenSpan=94.0`, `pass=true`. 키프레임 추가 후 필터 그래프는 flat keyframe(`aa=1.0000`)과 동일 페이드 `fade=t=in:st=0:.../fade=t=out:st=3:...`만 남아 픽셀 일치한다.
  - Rust 증거 테스트는 `FULLMOON_KF_ADD_FADE_PHASE=pre-fix|post-fix cargo test --offline -j 2 keyframe_add_fade_parity_evidence -- --ignored`로 각각 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`).
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.16.0, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **181 passed / 0 failed**(`verification/npm-test.log`, 직전 180건 + 신규 계약 테스트 1건).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`index-BOvA-f11.js` **500.58 kB / gzip 158.78 kB**, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **46 passed / 0 failed / 30 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트 1건은 ignored, 직전 29 ignored + 신규 1건).
  - `git diff --check` 통과. 테스트용 Vite/Chromium은 기동하지 않았고 Cargo·rustc·FFmpeg·ffprobe 잔여 프로세스 0개 확인. `release/client-1231-rc`·메인 저장소·타 레인·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 이 결함은 **키프레임 추가** 시 이미 존재하는 클립 페이드/전환을 키프레임 값에 baking하던 문제다. 키프레임을 먼저 만든 뒤 클립 fade를 켜는 정상 동작은 `transitionAlpha()`가 렌더 시 별도로 곱해지며 변경하지 않았다.
  - 실제 FFmpeg 픽셀 증거는 opacity 축(초록 채널 평균), `fadeIn/fadeOut`, flat keyframe 추가 시나리오 1종·4프레임이다. `posX/posY/scale/rotation`은 같은 `baseTransform` 경로를 사용하고 기존 키프레임 곡선·linear easing 보존·transition/auto-crossfade는 TS 계약 테스트로 검증했다. ease-in-out 구간 중간에 키를 추가하면 기존 스키마(`linear`/`ease-in-out`만 존재)에서 정확한 부분 곡선을 표현할 수 없어 새 키가 같은 easing 종류를 이어받되 중간 곡선은 원래 부분 smoothstep과 미세하게 달라질 수 있다(이번 수정의 초점인 fade baking과 별개).

### 실결함 수정: 프리뷰 미디어가 클립 끝 40 ms를 먼저 얼려 최종 2프레임·테일 오디오가 FFmpeg 내보내기와 어긋나던 문제 (2027-01-02)

- **원인**:
  - Rust/FFmpeg 내보내기는 미디어 클립을 `source_span` 전체로 트림한다(`trim=start=0:duration=source_span`, `atrim=start=0:duration=source_span`). 2.0초 클립이면 1.9833~2.0초의 마지막 60fps 프레임 2장(118·119)과 마지막 40ms 오디오까지 출력한다.
  - 반대로 TS 프리뷰의 `previewSourceTarget()`은 `Math.max(0, clip.sourceSpan - 0.04)`로 소스 시간을 40ms 먼저 clamp했고, `StudioPreview.tsx`의 `PreviewAudio`도 `clip.sourceSpan - 0.04`를 별도로 다시 구현해 `<video>`와 임베디드 `<audio>`가 함께 1.96초에 멈췄다. 60fps 2초 클립에서 1.9667초(프레임 118)와 1.9833초(프레임 119)는 프리뷰에서 재생되지 않았고, 타임라인 1.9833초에 멈춰도 프리뷰는 프레임 117을 보여줬다.
- **수정(TS/UI 프로덕션만 변경, Rust 프로덕션 무변경 + ignored FFmpeg 증거 테스트 추가)**:
  - `launcher/src/studio/model.ts`에 `PREVIEW_SOURCE_END_EPSILON = 0.0001`을 추가하고 `previewSourceTarget()`의 상한을 `sourceSpan - 0.04` → `sourceSpan - PREVIEW_SOURCE_END_EPSILON`으로 바꿨다. 정확히 EOF로 시크하지 않기 위한 0.1ms 가드만 남기고(60fps 프레임의 0.6%로 마지막 프레임 안쪽), `sourceSpan <= 0.0001 && freeze > 0.002`인 프리즈 전용 EOF clamp는 기존대로 `lastFrameTimestamp()`로 유지한다.
  - `launcher/src/screens/StudioPreview.tsx`의 `PreviewAudio`가 자체 0.04초 clamp를 버리고 `<video>`와 같은 `previewSourceTarget(clip, localTime, asset)`를 쓰도록 바꿨다(asset prop 타입에 `durationSec` 추가, 미사용 `previewClipSourceStart` import 제거). 이제 프리뷰 영상과 임베디드 오디오가 같은 목표 시간을 공유한다.
  - 계약 테스트 `E3: preview keeps the exporter's final 40 ms instead of clamping at sourceSpan - 0.04`와 Rust ignored 증거 테스트 `preview_tail_source_clamp_ffmpeg_evidence`(`FULLMOON_PREVIEW_TAIL_PHASE=pre-fix|post-fix`)를 추가했다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/preview-tail-source-clamp/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: 480×270@60·2초 H.264 CRF0+AAC. 프레임 0~117 초록, **프레임 118·119 빨강**, 880Hz 톤은 소스 1.98초부터 2.0초까지만. 프로젝트는 640×360@60 16:9, 클립 1개(`sourceStart=0`, `sourceSpan=2`, `speed=1`, `freeze=0`).
  - 수정 전(`pre-fix/model.json`, `pre-fix/browser.json`, `pre-fix/ffmpeg.json`): 타임라인 1.9833초(프레임 119)에서 TS `previewSourceTarget=1.96`, `previewClampsSource=0.0233333초(23.33ms)`, 모델 표시 프레임 117. 실제 headless Chromium 160.0.8195.19(실 Vite mock-core Studio UI, 119회 다음 프레임 스텝)에서 `<video>.currentTime=1.960001`·중앙 픽셀 RGB `[0,255,2]` **초록**, `<audio>.currentTime=1.96`, 오류 0. 같은 프로젝트를 Rust `render_core()` + FFmpeg 7.1.5로 렌더하면 필터 그래프는 `trim=start=0:duration=2.0000`·`atrim=start=0:duration=2.0000`, 출력 프레임 117 초록/118 빨강/119 빨강, 테일 톤 구간(1.982~1.998초) 피크 0.4505로 **프리뷰는 초록, 내보내기는 빨강**(`previewAgreesWithExport=false`; `pass=true`는 불일치 재현 확인).
  - 수정 후(`post-fix/model.json`, `post-fix/browser.json`, `post-fix/ffmpeg.json`): 같은 지점에서 TS `previewSourceTarget=1.9833333`, `previewClampsSource=0`, `previewSeekTime=1.9833348` → 모델 표시 프레임 **119**. 실제 브라우저 `<video>.currentTime=1.983334`·RGB `[254,0,0]` **빨강**, `<audio>.currentTime=1.983333`, 오류 0. 클립 끝 정확히 2.0초에서도 목표는 `1.9999`(0.1ms EOF 가드)로 마지막 프레임 119 안쪽이다. FFmpeg 출력은 수정 전과 동일(640×360@60 libx264 9,536 bytes, 118·119 빨강, 테일 톤 피크 0.4505)이며 이제 **프리뷰=내보내기**(`previewAgreesWithExport=true`).
  - 계약 테스트는 수정 전 소스(base `985c88c`)에 새 테스트만 얹어 `node --experimental-strip-types --test --test-name-pattern='preview keeps the exporter' scripts/studio-contract.test.ts` → **0 pass / 1 fail**(`PREVIEW_SOURCE_END_EPSILON` undefined), 수정 후 같은 명령 → **1 pass / 0 fail**(`pre-fix/contract-test.log`, `post-fix/contract-test.log`).
  - Rust 증거 테스트는 `FULLMOON_PREVIEW_TAIL_PHASE=pre-fix|post-fix CARGO_TARGET_DIR=... cargo test --offline -j 2 preview_tail_source_clamp_ffmpeg_evidence -- --ignored`로 각각 실제 FFmpeg 렌더 후 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`).
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **182 passed / 0 failed**(`verification/npm-test.log`, 직전 181건 + 신규 계약 테스트 1건).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`index-DaCVZjq6.js` **500.52 kB / gzip 158.76 kB**, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **46 passed / 0 failed / 31 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트 1건은 ignored, 직전 30 ignored + 1).
  - `SHA256SUMS` **42/42 OK**. `git diff --check` 통과. 테스트용 Vite는 lane 전용 포트 5961에서 실행 후 스크립트 트랩으로 종료, headless Chromium도 즉시 종료되어 이번 작업에서 기동한 Vite/Chromium/FFmpeg/Cargo 프로세스는 0개·lane 포트는 닫힘 확인. `release/client-1231-rc`·메인 저장소·타 레인·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실제 실측은 640×360@60 단일 클립의 **정지 프레임 스텝(프레임 119) 1조건**이며, headless Chromium 160(Vite mock-core)과 FFmpeg 7.1.5에 한정된다. 네이티브 WebKitGTK 창은 실행하지 않았다.
  - mock-core 미디어 import는 픽스처의 실제 60fps와 달리 `fps: 30`으로 보고했다(`ui-project.json`). 이번 클립은 `sourceStart=0`이라 프레임 그리드 정렬 영향이 없고, 표시 픽셀(초록→빨강)을 직접 읽어 검증했다. 실제 네이티브 import의 60fps 메타데이터 경로는 이 증거의 범위 밖이다.
  - 0.1ms EOF 가드는 의도적으로 남긴 값이다(60fps 프레임의 0.6%, 마지막 프레임 안쪽). `previewSeekTime()`의 1.5µs 마이크로초 보정 때문에 `<video>.currentTime(1.983334)`과 `<audio>.currentTime(1.983333)`은 약 1.5µs 다르다.
  - 재생 중 연속 시크·속도 변경·역재생·다중 트랙 믹스와 23.976/29.97 실제 렌더는 이 clamp 수정에 대해 재실측하지 않았다.

### 실결함 수정: 256개를 넘는 키프레임이 프리뷰에는 보이지만 FFmpeg 내보내기에서 잘리던 문제 (2027-01-02)

- **원인**:
  - Rust `normalize_project()`는 `clip.keyframes.truncate(256)`로 클립당 키프레임을 256개로 제한하지만, TS `normalizeProject()`와 `addKeyframeAt()`, Inspector의 Add 버튼에는 상한이 없었다. 그래서 사용자가 257번째 키프레임을 추가하면 `transformAt()`은 이를 포함해 프리뷰를 계산하지만, `render_core()`가 같은 프로젝트를 정규화하면서 257번째 이후 키프레임을 버려 FFmpeg 필터 그래프에서는 그 구간이 사라졌다.
  - Rust의 `truncate(256)`이 clamp·sort·dedupe **이전**에 실행돼, 저장/임포트 파일에 257개 이상의 키프레임이 뒤섞여 있으면 시간순 뒤쪽의 정상 키프레임이 아니라 먼저 들어온 임의의 키프레임을 남기는 문제도 함께 있었다.
- **수정(TS/Rust 프로덕션 + UI + 테스트)**:
  - `launcher/src/studio/model.ts`: `MAX_KEYFRAMES_PER_CLIP = 256`을 추가하고, `normalizeProject()`에서 clamp·sort·dedupe 이후 `dedupedKeyframes.slice(0, MAX_KEYFRAMES_PER_CLIP)`로 상한을 적용했다. `addKeyframeAt()`은 상한에 도달하면 프로젝트를 변경하지 않고 `keyframeId: null`을 반환한다(기존 타임스탬프 재선택은 기존 키프레임 id를 그대로 반환). 상한에 걸린 추가는 Undo/Redo 스텝이나 dirty 변경을 만들지 않는다.
  - `launcher/src/screens/StudioInspector.tsx`: 키프레임이 256개면 Add 버튼을 `disabled`로 막고, 툴팁과 상한 안내 문구를 표시한다. `launcher/src/i18n/en.ts`·`ko.ts`에 `keyframeLimitReached`/`keyframeLimitHint`를 동일하게 추가했다.
  - `launcher/src-tauri/src/studio.rs`: `MAX_KEYFRAMES_PER_CLIP: usize = 256`을 두고 `normalize_project()`의 clamp·sort·dedupe 뒤에 truncate하도록 옮겨 TS와 같은 "시간순 앞 256개" 규칙을 보장한다. `keyframe_value_expr_with_var()` 주석도 이 상수를 사용하도록 정리했다.
  - 계약 테스트 `E3: editor enforces the exporter's 256-keyframe limit in preview and Inspector`, Rust 단위 테스트 `normalize_project_applies_keyframe_cap_after_sort_clamp_and_dedupe`, ignored FFmpeg 증거 테스트 `keyframe_limit_parity_ffmpeg_evidence`(`FULLMOON_KF_LIMIT_PHASE=pre-fix|post-fix`)를 추가했다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/keyframe-limit-parity/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: 640×360 단색 초록 RGBA PNG, 프로젝트는 640×360@30 16:9·1.0초 이미지 클립 1개. 키프레임은 0~0.6초에 걸친 선형 opacity=1 키프레임 256개와 1.0초의 257번째 opacity=0 키프레임으로 구성했다. 두 단계 모두 같은 원본 257개 `seed.project.json`을 로드해 정규화한다. 감사 지점은 타임라인 0.9초(30fps 프레임 27).
  - 수정 전(`pre-fix/model.json`, `pre-fix/browser.json`, `pre-fix/ffmpeg.json`): TS `normalizeProject()` 결과가 **257개**(257번째 유지, 마지막 at=1.0초), 0.9초 `transformAt()` opacity **0.25**. `addKeyframeAt()`은 256개 상태에서도 257번째를 추가(**256→257**, `keyframeId` 반환). 실제 headless Chromium(Vite mock-core, 프로젝트 대화상자로 실제 로드)에서도 Inspector 칩이 **257개**·Add 버튼 활성, 0.9초 프리뷰 레이어 계산 opacity **0.25**, Add 클릭 후 **258개**·오류 0. 같은 `seed.project.json`을 Rust `render_core()` + FFmpeg 7.1.5로 렌더하면 Rust 정규화가 256개로 줄여 정적 `colorchannelmixer=aa=1.0000` 그래프로 내보내고, 프레임 27 중앙 RGB는 `[0,252,0]`(초록)이다. TS 예상 green=63.75·FFmpeg green=252.0으로 **Δ188.25**, 최대 Δ230.75, **프리뷰=내보내기 불일치**(`previewAgreesWithExport=false`; `pass=true`는 불일치 재현 확인).
  - 수정 후(`post-fix/model.json`, `post-fix/browser.json`, `post-fix/ffmpeg.json`): 같은 시드에서 TS 정규화가 **256개**(257번째 제거, 마지막 at=0.6초), 0.9초 opacity **1.0**. `addKeyframeAt()`은 256→256으로 거부(`keyframeId:null`, 프로젝트 객체 동일). 실제 브라우저에서도 Inspector 칩 **256개**·Add 버튼 `disabled=true`·한국어 상한 안내 표시, Add 클릭은 무시되어 256개 유지, 0.9초 프리뷰 레이어 opacity **1**, 오류 0. 같은 시드의 FFmpeg 출력 프레임 27 RGB `[0,252,0]`·green **252.0**으로 TS 예상 green **255.0**, **Δ3.0**(H.264/YUV 범위 오차), 최대 Δ3.0, **프리뷰=내보내기 일치**(`previewAgreesWithExport=true`). 출력은 양 단계 모두 640×360@30 H.264 libx264 30프레임 1.000초 4,310 bytes다.
  - 계약 테스트는 수정 전 소스에 새 테스트만 얹어 `node --experimental-strip-types --test --test-name-pattern="editor enforces" scripts/studio-contract.test.ts` → **0 pass / 1 fail**(`model.MAX_KEYFRAMES_PER_CLIP` undefined), 수정 후 같은 명령 → **1 pass / 0 fail**(`pre-fix/contract-test.log`, `post-fix/contract-test.log`). Rust 증거 테스트는 `FULLMOON_KF_LIMIT_PHASE=pre-fix|post-fix CARGO_TARGET_DIR=... cargo test --offline -j 2 keyframe_limit_parity_ffmpeg_evidence -- --ignored`로 각각 실제 FFmpeg 렌더 후 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`).
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.16.0, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **183 passed / 0 failed**(`verification/npm-test.log`, 직전 182건 + 신규 계약 테스트 1건).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`dist/assets/index-Cz9SUi7y.js` **501.06 kB / gzip 158.93 kB**, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **47 passed / 0 failed / 32 ignored**(`verification/cargo-test-studio.log`; 신규 Rust 단위 테스트 1건 통과, 신규 FFmpeg 증거 테스트 1건은 ignored).
  - `git diff --check` 통과. 테스트용 Vite는 lane 전용 포트 5962에서 실행 후 스크립트 트랩으로 종료, headless Chromium도 즉시 종료되어 잔여 Vite/Chromium/FFmpeg/Cargo 프로세스 0개·포트 닫힘 확인. `release/client-1231-rc`(`d5495a1`)·메인 저장소·타 레인·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실제 미디어 실측은 640×360@30 이미지 클립 1개·1초·H.264(libx264), FFmpeg 7.1.5와 headless Chromium 1259(Vite mock-core) 1세션에 한정된다. 네이티브 WebKitGTK 창, 4K/장시간 타임라인, 다른 fps/코덱은 재실측하지 않았다.
  - 브라우저 증거는 Inspector 칩 수·Add 버튼 disabled·툴팁/안내 문구와 프리뷰 레이어의 계산 opacity를 읽었고, 브라우저 캔버스 픽셀을 직접 측정하지는 않았다(FFmpeg 픽셀 측정은 별도).
  - 상한 규칙은 clamp·sort·dedupe 후 **시간순 앞 256개 유지**다. 이미 257개 이상이 들어 있는 기존 저장 프로젝트를 열면 257번째 이후는 로드 시 잘린다. 수정 전 Rust는 정렬 전에 앞 256개를 잘라 시간순 뒤쪽의 정상 키프레임이 먼저 선택될 수 있었고, 이번 수정으로 그 불일치도 없앴다.
  - 상한 상태에서도 이미 있는 타임스탬프를 재선택하면 기존 키프레임 id를 반환한다(새 편집이 아님). 키프레임을 하나 삭제하면 다시 추가할 수 있으며, 클립 분할은 양쪽 절반에 각각 최대 256개 상한을 독립 적용한다.
  - 이번 변경은 키프레임 상한 경로만 실측했고 PiP 크롭/블렌드·오디오 더킹/노멀라이즈·다중 트랙 프리뷰/내보내기·프로젝트 저장/복구·범용 내보내기 프리셋의 다른 경로는 재감사하지 않았다.

### 실결함 수정: 프리뷰 스테이지 레터박스 배경이 테마별 검정으로 남고 FFmpeg 내보내기 캔버스는 남색(#070B1A)이던 문제 (2027-01-02)

- **원인**:
  - Rust `RenderGraph::new()`는 영상 그래프의 캔버스를 항상 `color=c=0x070B1A`(RGB 7,11,26)로 만들고, contain-fit 클립은 그 위에 `force_original_aspect_ratio=decrease`로 축소 합성한다. 정사각/세로 클립의 필러박스나 투명 여백은 내보내기에서 `#070B1A` 남색으로 채워진다.
  - 그런데 `.studio-shell` 프리뷰 스테이지 배경 토큰 `--studio-stage-void`는 라이트 테마 `#07080A`(RGB 7,8,10), 다크 테마 `#050608`(RGB 5,6,8)로 테마마다 다른 검정이었고, `.studio-stage`가 이 토큰을 `background: var(--studio-stage-void)`로 사용한다. 그래서 같은 16:9 프로젝트의 contain 클립 레터박스가 프리뷰와 내보내기에서 다른 색으로 보였다. 100×100 초록 PNG 1개(1초)를 16:9 스테이지에 contain으로 올리면 양쪽 바가 라이트 `[7,8,10]`, 다크 `[5,6,8]`로 보이지만 실제 FFmpeg 출력 바는 H.264/YUV 변환 후 `[6,10,25]`였다.
  - 이 색은 `fadc60a`의 NLE UI 리디자인 때 `.studio-stage { background: #070B1A }`를 테마 토큰으로 바꾸면서 도입됐다. `--studio-stage-bg`(스테이지 바깥 모니터 서라운드)는 의도적으로 라이트/다크가 다르므로 건드리지 않고, 스테이지 내부(캔버스와 같은 면)의 void 색만 내보내기와 맞춰야 했다.
- **수정(fix-first; `launcher/src/styles/studio.css` + 계약 테스트 + Rust ignored 증거 테스트)**:
  - `.studio-shell`(라이트)과 `[data-theme="dark"] .studio-shell`의 `--studio-stage-void`를 모두 `#070B1A`로 통일하고, Rust `0x070B1A` 캔버스와 맞춰야 한다는 주석을 추가했다. `.studio-stage-scroll`의 `--studio-stage-bg`와 다른 테마 토큰·레이아웃은 변경하지 않았다. 영상 그래프·코덱·프리셋 동작은 바꾸지 않는다.
  - 계약 테스트 `E3: preview stage void matches the exporter canvas color in both themes`를 추가했다. Rust 그래프의 `color=c=0x......` 캔버스 값을 실제로 읽어, `.studio-stage`가 `var(--studio-stage-void)`를 배경으로 쓰는지와 라이트·다크 토큰이 그 값과 같은지 단언한다. 하드코딩된 CSS 값이 아니라 Rust 캔버스와의 패리티를 잠근다.
  - 실제 FFmpeg 증거 테스트 `stage_background_parity_ffmpeg_evidence`(ignored)를 추가했다. TS `project.json`(640×360@30·16:9·100×100 `#00FF00` PNG·contain·`backgroundBlur=false`)을 `render_core()`로 실제 H.264 렌더한 뒤, 헤드리스 Chromium이 측정한 라이트/다크 스테이지 PNG의 좌우 바 픽셀과 FFmpeg 프레임 0 픽셀을 비교한다. `FULLMOON_STAGE_BG_PHASE=pre-fix|post-fix`로 단계를 선택한다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/stage-background-parity/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: `fixtures/green-square-100.png` 100×100 `#00FF00` 불투명 PNG(355 bytes, `make-fixture.sh`로 생성, sha256 `5a471553…b4b683`). 프로젝트는 640×360@30 16:9·이미지 클립 1개(1초)·`fit=contain`·`backgroundBlur=false`.
  - 수정 전(`pre-fix/browser.json`, `pre-fix/light-stage.png`, `pre-fix/dark-stage.png`, `pre-fix/ffmpeg.json`): 실제 headless Chromium(Vite mock-core, 새 빈 프로젝트에 파일 업로드·타임라인 추가, 프로젝트 대화상자 경유, 오류 0)에서 스테이지 760×428·이미지 `objectFit=contain`·초록 이미지 경계 `x=167..592, y=2..425`. 좌우 바 평균 RGB는 라이트 `[7,8,10]`, 다크 `[5,6,8]`이고 중앙 초록은 `[0,254,0]`였다. 화면의 computed background도 각각 `rgb(7, 8, 10)`/`rgb(5, 6, 8)`. 같은 프로젝트의 FFmpeg 출력(640×360@30 libx264 1.000초, 4,404 bytes) 좌우 바는 `[6,10,25]`(내보내기 캔버스 `#070B1A`의 YUV/H.264 오차)로, 프리뷰-내보내기 최대 채널 차이 **17**(라이트 15, 다크 17)였다(`previewAgreesWithExport=false`; `pass=true`는 불일치 재현 확인). 계약 테스트는 수정 전 소스에 새 테스트만 얹어 **0 pass / 1 fail**(`light stage void must match #070b1a: actual #07080a`).
  - 수정 후(`post-fix/browser.json`, `post-fix/light-stage.png`, `post-fix/dark-stage.png`, `post-fix/ffmpeg.json`): 같은 UI 경로에서 computed stage background와 좌우 바 평균이 라이트·다크 모두 `rgb(7, 11, 26)`/`[7,11,26]`으로 정확히 `#070B1A`가 됐다. 중앙 초록 `[0,254,0]`, 이미지 경계·스테이지 크기·스크롤 서라운드(라이트 `[26,27,31]`, 다크 `[13,14,17]`)는 그대로다. FFmpeg 그래프는 `color=c=0x070B1A:s=640x360:r=30:d=1.000`·`force_original_aspect_ratio=decrease`를 유지하고 출력 바는 `[6,10,25]`로 동일하다. 프리뷰-내보내기 최대 채널 차이 **1.0**(코덱/픽셀 범위 오차), 스테이지 바 RGB vs `#070B1A` 토큰 차이 **0**으로 `previewAgreesWithExport=true`. 계약 테스트 수정 후 **1 pass / 0 fail**(`post-fix/contract-test.log`), Rust 증거 테스트 pre/post 각각 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`).
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.16.0, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **184 passed / 0 failed**(`verification/npm-test.log`, 직전 183건 + 신규 계약 테스트 1건).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`dist/assets/index-CXvD2ZEv.js` **501.06 kB / gzip 158.93 kB**, `dist/assets/index-BdzJB_3w.css` 148.44 kB, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **47 passed / 0 failed / 33 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트 1건은 ignored).
  - `git diff --check` 통과. 테스트용 Vite는 lane 전용 포트 5963에서 실행 후 스크립트 트랩으로 종료, headless Chromium도 즉시 종료되어 잔여 Vite/Chromium/FFmpeg/Cargo 프로세스 0개·포트 닫힘 확인. `release/client-1231-rc`(`d5495a1`)·메인 저장소·타 레인·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실제 실측은 640×360@30 16:9·100×100 불투명 초록 PNG 1클립·정지 프레임 0(1초 클립) 조건이며, FFmpeg 7.1.5와 headless Chromium 1259(Vite mock-core) 1세션에 한정된다. 브라우저 UI는 새 빈 프로젝트 기본값(1920×1080@60)에서 업로드했고, Rust 렌더는 `project.json`의 640×360@30으로 수행했다. 스테이지 void 색은 해상도·fps와 무관한 토큰이라 색 패리티 비교에는 영향이 없지만 동일 해상도에서의 픽셀 비교는 아니다. 네이티브 WebKitGTK 창·4K·장시간 타임라인·다른 코덱은 재실측하지 않았다.
  - H.264/YUV 4:2:0 변환 때문에 FFmpeg 바 `[6,10,25]`와 UI 토큰 `[7,11,26]` 사이에는 채널당 1의 오차가 남는다. 이번 수정은 캔버스 배경색 패리티만 다루며, 투명 PNG/알파 WebM·MOV의 알파 합성 경로, 다중 트랙 레터박스, PiP 크롭/블렌드·오디오 더킹/노멀라이즈는 재감사하지 않았다.
  - `--studio-stage-void`는 이제 라이트/다크 동일값이다. 스테이지 바깥 서라운드(`--studio-stage-bg`)는 테마별로 유지되므로 테마 전환 시 UI 크롬은 바뀌지만 스테이지 내부 캔버스 면은 내보내기와 같은 색으로 고정된다.

### 실결함 수정: 클립 속도 변경이 키프레임을 새 타임라인에 재매핑하지 않아 애니메이션이 평탄화되던 문제 (2027-01-02)

- **원인**:
  - 키프레임 `at`은 클립 시작 기준 타임라인 초 단위인데 `changeClipSpeed()`는 `clip.speed`와 `clip.duration = sourceSpan / speed + freeze`만 바꾸고 `clip.keyframes`를 그대로 두었다.
  - 타임라인은 10초 1× 미디어 클립(키프레임 0초 scale 0.3 → 5초 0.9 → 10초 0.3, linear)을 2×로 바꾸면 duration 5초가 되지만 키프레임은 `[0,5,10]`로 남는다. 이어지는 `normalizeProject()`가 10초 키를 5초로 clamp하고 같은 시각 dedupe에서 나중 0.3이 내부 피크 0.9를 덮어써, **프리뷰와 FFmpeg 내보내기 모두 0.3s→0.9s→0.3s 곡선이 상수 0.3으로 평탄화**됐다. 0.5×로 바꾸면 duration 20초가 되지만 애니메이션은 5초에 끝나고 15초 동안 마지막 값 0.3이 유지됐다.
- **수정(TS 모델만 변경, Rust 프로덕션/FFmpeg 그래프 무변경 + ignored FFmpeg 증거 테스트 추가)**:
  - `launcher/src/studio/model.ts`에 `remapKeyframesForSpeed(keyframes, oldBase, newBase, newDuration)`를 추가했다. `base = sourceSpan / speed`(프리즈 앞 실제 재생 길이) 기준으로 소스 구간 안의 키프레임은 `at * newBase / oldBase`로 같은 소스 순간을 유지하고, 프리즈 홀드 구간(`at > oldBase`)의 키프레임은 `newBase + (at - oldBase)`로 소스 끝 기준 실시간 오프셋을 유지한다. 키프레임 id·값·easing은 보존하고 정렬 후 `normalizeProject()`가 기존 clamp/dedupe를 수행한다.
  - `changeClipSpeed()`는 변경 전후 `oldBase/newBase`를 계산해 새 duration을 확정하기 전에 이 함수를 적용한다. speed 1×→2×의 10초 예시는 `[0, 2.5, 5]`, 2×→0.5×는 `[0, 10, 20]`이 되고, 10초 소스 + 2초 프리즈 클립을 2×로 바꾸면 `[0, 2.5, 5, 7]`(duration 7초)이 된다.
  - 계약 테스트 `E3: changing clip speed remaps keyframes to the new clip timeline instead of flattening them`과 Rust ignored 증거 테스트 `speed_keyframe_remap_parity_evidence`(`FULLMOON_SPEED_KF_PHASE=pre-fix|post-fix`)를 추가했다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/speed-keyframe-remap/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: 640×360@30 10초 H.264, 중앙 100×100 `#00FF00` 사각형(8,593 bytes). 프로젝트는 640×360@30 16:9 미디어 클립 1개(sourceStart 0, sourceSpan 10, speed 1, freeze 0), linear 키프레임 `0s scale 0.3 / 5s 0.9 / 10s 0.3`.
  - 수정 전(`pre-fix/model.json`, `pre-fix/ffmpeg.json`, `pre-fix/speed-kf-pre-fix.mp4`): 모델은 `duration=5`, 키프레임 `[k0@0=0.3, k2@5=0.3]`으로 내부 k1@2.5=0.9가 사라졌고 0~5초 샘플이 전부 0.3이었다. 실제 FFmpeg 렌더의 초록 박스 폭은 참조 10초 클립의 같은 소스 순간(1/3/5/7/9초)에서 **42 / 67 / 91 / 67 / 42 px**인데 2× 출력은 **30 / 30 / 30 / 30 / 30 px**로 완전히 평탄화됐다(`maxWidthDeltaPx=61`, `maxHeightDeltaPx=60`, `referenceWidthSpanPx=49` vs `speedWidthSpanPx=0`, 출력 길이 10.0초/5.0초, 크기 68,532/12,732 bytes, `pass=true`는 불일치 재현 확인).
  - 수정 후(`post-fix/model.json`, `post-fix/ffmpeg.json`, `post-fix/speed-kf-post-fix.mp4`): 모델 키프레임은 `[k0@0=0.3, k1@2.5=0.9, k2@5=0.3]`, 0/1.25/2.5/3.75/5초 샘플은 `0.3 / 0.6 / 0.9 / 0.6 / 0.3`. 실제 FFmpeg 렌더의 초록 박스 폭도 참조와 프레임별 완전 일치(**42 / 67 / 91 / 67 / 42 px**, `maxWidthDeltaPx=0`, `maxHeightDeltaPx=0`, `speedWidthSpanPx=49`, 출력 640×360@30·`libx264`·gpu=false·길이 5.0초·38,619 bytes)로 곡선이 보존됐다.
  - Rust 증거 테스트는 `FULLMOON_SPEED_KF_PHASE=pre-fix|post-fix cargo test --offline -j 2 speed_keyframe_remap_parity_evidence -- --ignored --nocapture`로 각각 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`). 계약 테스트는 수정 전 `pre-fix/contract-test.log` **0 pass / 1 fail**(실제 `[k0@0=0.3, k2@5=0.3]` vs 기대 `[k0@0=0.3, k1@2.5=0.9, k2@5=0.3]`), 수정 후 `post-fix/contract-test.log` **1 pass / 0 failed**.
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **185 passed / 0 failed**(`verification/npm-test.log`, 직전 184건 + 신규 계약 테스트 1건).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`dist/assets/index-DekG1hSO.js` **501.34 kB / gzip 159.01 kB**, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **47 passed / 0 failed / 34 ignored**(`verification/cargo-test-studio.log`; 신규 FFmpeg 증거 테스트 1건은 ignored).
  - `git diff --check` 통과. 이번 변경은 모델·계약 테스트·ignored 증거 테스트뿐이며 UI/Vite/Chromium은 기동하지 않았다. 테스트용 FFmpeg/Cargo 잔여 프로세스 0개 확인. `release/client-1231-rc`·메인 저장소·타 레인·push·프로덕션 무접촉. 로컬 커밋 1건 후 clean 유지.
- **한계(정직)**:
  - 실제 FFmpeg 실측은 640×360@30 미디어 클립 1개, linear `scale` 키프레임 2개 구간, 1×→2× 속도 변경과 대응 소스 시점 5프레임이다. `posX/posY/rotation/opacity`, ease-in-out 곡선, 오디오 클립, 프리즈 홀드 구간은 같은 `remapKeyframesForSpeed()`와 모델 계약 테스트로 검증했고 각 축·easing·프리즈 조합을 개별 FFmpeg 렌더로 실측하지는 않았다.
  - 연속 속도 변경(2×→4×, 1×→0.25×), 키프레임이 소스 구간과 프리즈 경계를 걸친 경우, 프로젝트 저장·복구 왕복은 같은 순수 함수 경로와 계약 테스트 일부로만 확인했다. UI Inspector 슬라이더/프리셋을 실제 포인터로 조작하거나 headless Chromium 픽셀을 측정하지는 않았다.
  - 속도 변경은 키프레임 시각만 재매핑한다. 클립 길이 변경에 따라 auto-crossfade는 `normalizeProject()`의 기존 인접 클립 overlap 재계산을 따르며, 이번 실측에는 인접 클립·전환이 없는 단일 클립만 포함했다.

### 실결함 수정: 오디오 더킹 게이트가 FFmpeg 프레임 단위로 지연돼 프리뷰와 내보내기 경계가 어긋나던 문제 (2027-01-02)

- **원인**:
  - 프리뷰 `audioMixAt()`/`clipAudioGain()`은 보이스 클립이 활성인 정확한 타임라인 순간(`time >= voice.start && time < voice.end`)에 더킹 클립 게인을 0.28로 즉시 전환한다. 48 kHz 샘플 격자로 보면 voice가 1.0~2.0초일 때 첫 더킹 샘플은 **48000**(1.0초), 마지막 더킹 샘플은 **95999**(1.999979초), 96000(2.0초)부터 다시 unity다.
  - Rust 내보내기 `RenderGraph::finalize()`는 이 창을 `volume=0.2800:enable='gte(t,1.0000)*lt(t,2.0000)'`로 적용했다. FFmpeg의 `volume` 필터 timeline `enable`은 오디오 프레임마다 한 번만 평가되며, `build_audio_node()`의 `aresample=48000,aformat=...` 뒤 프레임 크기는 4096 샘플(85.33ms)이었다. 경계를 포함한 프레임이 통째로 이전 상태로 처리돼 더킹 시작과 해제가 다음 프레임 경계로 밀렸다. 또한 `adelay`가 만든 프레임 PTS는 경계에서 `t`가 1 ulp 아래(0.9999999999999999)로 계산돼 `gte(t,1.0)`도 경계 샘플을 놓칠 수 있었다.
  - 직전 기록의 "voice 경계에서 최대 오디오 프레임 1개(≈21ms) 계단"이라는 한계 서술은 실제보다 낙관적이었다. 이 그래프에서는 프레임이 4096 샘플(85.33ms)이라 지연이 최대 한 프레임(≈85ms)까지 커질 수 있고, 실측에서는 시작이 **+24.0ms(1152 샘플)**, 해제가 **+48.0ms(2304 샘플)** 늦었다.
- **수정(fix-first, Rust 내보내기 그래프 + 계약/증거 테스트)**:
  - `launcher/src-tauri/src/studio.rs`: `finalize()`의 더킹 래퍼를 `volume=0.2800:enable='...'`에서 `aeval=exprs='val(0)*if(gte(n,...)*lt(n,...),0.2800,1)|val(1)*...':c=stereo,aformat=sample_fmts=fltp:channel_layouts=stereo`로 바꿨다. `aeval`의 `n`은 `adelay` 이후 클립 라벨의 전역 48 kHz 샘플 인덱스이므로 프레임 크기·PTS 반올림과 무관하다.
  - `audio_duck_enable()`(타임라인 `t` 식)을 `audio_duck_sample(seconds) = ceil(max(0, seconds) * 48000 - 1e-6)` + `audio_duck_exprs(windows)`로 교체했다. 시작은 첫 포함 샘플(`gte(n,startSample)`), 끝은 첫 제외 샘플(`lt(n,endSample)`)로 프리뷰의 반개구간 `[start, end)` 계약과 48 kHz 샘플 격자에서 정확히 일치한다. 정적 `volume={gain}`, normalize, `afade`, `adelay`, `amix`, 4× soft-knee limiter 경로는 그대로다.
  - 기존 Rust 단위/증거 테스트의 그래프 기대값을 새 `aeval` 식으로 갱신했고, 비-ignored Rust 단위 테스트 `audio_duck_windows_use_exact_48khz_sample_indices`, TS 계약 테스트 `E3: ducking boundaries match the preview sample grid instead of FFmpeg's frame gate`, ignored FFmpeg 증거 테스트 `audio_ducking_boundary_parity_evidence`(`FULLMOON_AUDIO_DUCK_PHASE=pre-fix|post-fix`)를 추가했다.
- **재현·실측** (`/mnt/ssd120/evidence/fullmoon-studio/audio-ducking-boundary/`, `comparison.json`·`SHA256SUMS` 포함):
  - 픽스처: 48 kHz stereo PCM WAV 2개. 베드 `bed-440.wav` = 4.0초 `0.25*cos(2π·440t)`(1.0/2.0초에서 피크), 보이스 `voice-2200.wav` = 1.0초 `0.02*cos(2π·2200t)`. TS가 `createBlankProject()`+`mediaClipFromAsset()`+`addClip()`+`normalizeProject()`로 만든 실제 요청을 Rust가 역직렬화해 `render_core()`로 640×360@30 H.264/AAC 렌더했다.
  - TS 프리뷰(`model.json`, `audioMixAt()`): 0.999979초(unity) → 1.0초(**0.28**) → 1.999979초(**0.28**) → 2.0초(unity). 경계 판정 4건 모두 true.
  - 수정 전(`pre-fix/ffmpeg.json`, `audio-duck-pre-fix.mp4` 89,615 bytes / reference 89,612 bytes): 그래프 `volume=0.2800:enable='gte(t,1.0000)*lt(t,2.0000)'`, 디코드 PCM 192,512프레임. 첫 더킹 샘플 **49152 (1.024초, +1152 샘플/+24.0ms)**, 마지막 더킹 샘플 **98303 (2.047979초, end 오차 +2304 샘플/+48.0ms)**. 베드 감쇠(최소자승)는 0.95~1.0초 **0.0002**, 1.0~1.05초 **0.3715**(구간 절반만 더킹), 1.5~1.6초 **0.7169**, 2.0~2.05초 **0.6857**(해제 지연). `pass=true`는 불일치 재현 확인.
  - 수정 후(`post-fix/ffmpeg.json`, `audio-duck-post-fix.mp4` 89,424 bytes / reference 89,612 bytes): 그래프 `aeval=exprs='val(0)*if(gte(n,48000)*lt(n,96000),0.2800,1)|val(1)*if(gte(n,48000)*lt(n,96000),0.2800,1)':c=stereo,...`. 첫 더킹 샘플 **48000 (1.000초, 오차 0)**, 마지막 더킹 샘플 **95999 (1.999979초, 오차 0)**. 감쇠는 0.95~1.0초 **0.0068**, 1.0~1.05초 **0.7186**, 1.5~1.6초 **0.7155**, 1.95~2.0초 **0.7171**, 2.0~2.05초 **-0.0033**로 프리뷰 계약과 샘플 경계·레벨 모두 일치(중간 구간 감쇠 -10.92 dB, 계약 -11.06 dB, AAC 손실 오차 범위).
  - 계약 테스트는 수정 전 `pre-fix/contract-test.log` **0 pass / 1 fail**, 수정 후 `post-fix/contract-test.log` **1 pass / 0 fail**. Rust 증거 테스트는 `FULLMOON_AUDIO_DUCK_PHASE=pre-fix|post-fix cargo test --offline -j 2 audio_ducking_boundary_parity_evidence -- --ignored`로 각각 **1 passed / 0 failed**(`pre-fix/ffmpeg-evidence.log`, `post-fix/ffmpeg-evidence.log`).
- **검증** (Haswell 4 logical cores Intel i5-4460, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0; `verification/environment.txt`):
  - `npm test` → **186 passed / 0 failed**(`verification/npm-test.log`, 직전 185건 + 신규 계약 테스트 1건).
  - `npx tsc --noEmit` → 통과, 출력 0바이트(`verification/tsc.log`).
  - `npm run build` → 통과(`dist/assets/index-DekG1hSO.js` **501.34 kB / gzip 159.01 kB**, `verification/npm-build.log`).
  - `cargo test --offline -j 2 studio` → **48 passed / 0 failed / 35 ignored**(`verification/cargo-test-studio.log`; 직전 47 passed/34 ignored + 신규 비-ignored 테스트 1건, 신규 ignored 증거 테스트 1건).
  - `git diff --check` 통과. Cargo·rustc·FFmpeg·ffprobe 잔여 프로세스 0개 확인. `release/client-1231-rc`(`d5495a15f93718896fb76d0906112365c840ef1c`)·메인 저장소·타 레인·push·프로덕션 무접촉. 로컬 커밋 1건 후 worktree clean.
- **한계(정직)**:
  - 실제 FFmpeg 실측은 48 kHz stereo WAV 2클립(4초 베드 + 1초 보이스), 640×360@30 H.264/AAC 1조건이다. 다중 보이스 창·겹침, 다른 샘플레이트 소재(48 kHz로 리샘플됨), 긴 타임라인, `atempo`·프리즈·분할 세그먼트와 조합된 더킹 경계는 같은 `audio_duck_sample()`/`audio_duck_exprs()` 경로와 Rust 단위 테스트로만 검증했다.
  - 프리뷰는 연속 시간 `audioMixAt()` 계약이고 내보내기는 48 kHz 샘플 격자로 해석하므로, 샘플 사이(≤1/48000초 = 20.8µs)에 걸친 voice 시작/끝은 첫 샘플로 올림된다. 실제 프리뷰 UI는 애니메이션 프레임마다 `audioMixAt()`을 다시 계산해 GainNode/`el.volume`에 반영하므로(기존 동작), UI 청취 경계 정밀도는 모델 계약보다 거칠 수 있다. AAC 인코딩/디코딩 손실은 남지만 이번 측정에서는 샘플 경계가 정확히 보존됐다.
  - `aeval`은 샘플 단위로 식을 평가하므로 더킹 클립마다 48 kHz에서 부가 연산이 든다. 단일 스레드 600초 stereo 톤 기준 `aeval` **4.70초** vs 기존 `volume` **0.36초**(`-threads 1 -filter_threads 1`, 같은 호스트)로 약 1.2% 실시간 비용이며, 4× limiter `aeval`(192 kHz)에 비하면 훨씬 작다. 다중 트랙·긴 타임라인·저사양 기기에서의 처리량 영향은 별도 실측하지 않았다.
  - 이번 수정은 더킹 게이트의 시간 정밀도만 다룬다. normalize(피크 기반), `afade` 페이드 커브, 4× soft-knee limiter, AAC true-peak 트림의 레벨/시간 계약은 변경하지 않았고 재감사하지도 않았다.

### 실결함 수정: 2ms 이하 오디오 페이드·자동 크로스페이드가 내보내기에서 사라지던 문제 (2027-01-02)

- **작업 범위/기준**: `/mnt/ssd120/lane-fullmoon-studio`, `feat/clips-studio`, 시작 HEAD **`0867c62a1959bc985e597b3214c4e1a1bb2d5fad`**. `release/client-1231-rc` **`d5495a15f93718896fb76d0906112365c840ef1c`** 불변. 오디오 페이드 패리티 결함 **1건**만 수정하며, 로컬 커밋 1건으로 마감한다(push 없음). 최종 커밋·refs·clean 여부는 아래 증거의 `verification/commit.txt`, `verification/final-audit.json`에 기록한다.
- **실결함/원인**:
  - `model.ts`의 `transitionAlpha()` → `clipAudioGain()`은 길이가 양수인 모든 명시적 페이드와 자동 겹침 페이드를 곱한다. 반면 Rust `RenderGraph::build_audio_node()`는 **`fade_in > 0.002` / `fade_out > 0.002`**일 때만 `afade`를 생성했다.
  - 따라서 유효한 1ms 페이드인·2ms 페이드아웃이 내보내기에서는 하드 컷이 됐다. UI 슬라이더의 0.05초 스텝과 무관하게, 스냅을 끈 클립 위치 편집/불러온 프로젝트의 **1ms 겹침**도 자동 크로스페이드로 정규화되므로 실제 타임라인에서 재현된다. 같은 위상 신호 두 개의 겹침은 프리뷰 합산 게인 1 대신 내보내기 게인 2가 되어 순간 피크가 생겼다.
  - 단순히 조건만 `>0`으로 바꾸면 기존 `d={:.4}`가 아주 짧은 양수 길이를 `d=0`으로 반올림할 수 있고 소재 샘플레이트에 따라 시간→샘플 변환도 달라진다.
- **수정**:
  - `studio.rs`: 오디오의 48kHz/stereo 변환을 페이드 **앞**으로 이동한다. `audio_fade_samples()`로 경계를 가장 가까운 48kHz 샘플에 반올림하고, 모든 양수 길이에 `afade=t=in:ss=0:ns=N` / `afade=t=out:ss=S:ns=N`을 생성한다. 양수 `N`은 최소 1샘플로 보장하며, 길이 0에는 페이드를 생성하지 않는다.
  - `model.ts`: 기존 연속 시간 게인 정책은 유지하며, 짧은 양수 페이드/내보내기 샘플 양자화 계약을 주석으로 명시했다. 비디오 알파 페이드 임계값, normalize/ducking/limiter/AAC 트림 정책은 변경하지 않았다.
  - `studio-contract.test.ts`: 1/96000초·1/48000초·1ms·2ms·50ms 명시적 페이드와 길이 0, 1ms 자동 겹침의 프리뷰 게인 및 네이티브 그래프 연결을 검증한다. 수정 전 **0 pass / 1 fail**, 수정 후 **1 pass / 0 fail**.
  - Rust 비-ignored 회귀 테스트 `positive_audio_fades_have_no_two_millisecond_dead_zone`: 위 경계값 + 0.75초 중첩 페이드의 그래프, 1ms 자동 크로스페이드, 고정 샘플레이트 변환 순서를 검사한다. 수정 전 **0 passed / 1 failed**, 수정 후 `studio` 전체 테스트에서 통과. 기존 2초 크로스페이드 그래프 단언도 동등한 `ss`/`ns` 표기로 갱신했다.
- **실제 FFmpeg 전후 실측**: `/mnt/ssd120/evidence/fullmoon-studio/audio-short-fade/` (`README.md`, `comparison.json`, `SHA256SUMS`).
  - 외부 음원 없이 1kHz/피크 0.2의 합성 stereo float WAV(8/48/96kHz)를 생성했다. 실제 TS 모델의 `createBlankProject()`·`addClip()`·`normalizeProject()`·`presetToRenderRequest()`로 요청을 만들고, **모든 48kHz 샘플의 `audioMixAt()` 결과**로 기준 PCM을 생성했다. Rust는 동일 요청을 역직렬화하여 네이티브 오디오 그래프 PCM과 실제 `render_core()`의 640×360@30 H.264/AAC MP4를 각각 렌더했다.
  - 측정값은 페이드/겹침 구간의 기준 신호 대비 RMSE(선형 진폭)이며, 각 행은 해당 조건의 구간 중 최대값이다.

  | 조건 | 수정 전 PCM RMSE | 수정 후 PCM RMSE | 수정 전 AAC RMSE | 수정 후 AAC RMSE |
  | --- | ---: | ---: | ---: | ---: |
  | 48kHz 명시적 1ms in / 2ms out | 0.085565109 | 0.000023921 | 0.085025971 | 0.000311410 |
  | 48kHz 자동 1ms 크로스페이드 | 0.141296700 | 0.000002283 | 0.140198780 | 0.000235031 |
  | 8kHz 명시적 1ms in / 2ms out | 0.085564322 | 0.000134493 | 0.085025971 | 0.000311349 |
  | 96kHz 명시적 1ms in / 2ms out | 0.085566258 | 0.000024013 | 0.085025971 | 0.000311410 |
  | 48kHz 50ms 대조군 | 0.000001322 | 0.000001322 | 0.000272511 | 0.000272511 |

  - 전후 프리뷰 기준 PCM이 모두 동일함을 확인했다. `compare-evidence.py`는 짧은 페이드의 수정 후 PCM RMSE <0.001, AAC RMSE <0.005 및 PCM 오차 100배 이상 감소를 단언한다. **50ms 대조군의 내보내기 PCM은 전후 바이트 단위 동일**하다.
  - `audio_short_fade_parity_evidence`는 전후 각각 **1 passed / 0 failed**. `pre-fix`의 pass는 패리티 성공이 아니라 **불일치 재현 성공**이다. 필터·PCM·MP4·ffprobe·로그·기준/최종 소스를 함께 보존했다.
  - 별도로 기존 `audio_crossfade_render_evidence`를 새 증거 하위 디렉터리에서 재실행: **1 passed / 0 failed**, 2초 크로스페이드 최대 진폭 오차 **0.000000534**(허용 0.012). 이전 증거는 덮어쓰지 않았다.
- **필수 검증** (Haswell, Node v22.23.5, Rust/Cargo 1.100.0, FFmpeg 7.1.5; 상세 환경/명령은 `verification/`):
  - `npm test` → **187 passed / 0 failed**.
  - `npx tsc --noEmit` → **통과**, 로그 0바이트.
  - `npm run build` → **통과** (`index-DekG1hSO.js` 501.34 kB / gzip 159.01 kB; 기존 500kB 청크 경고는 남음).
  - `cargo test --offline -j 2 studio` → **49 passed / 0 failed / 36 ignored**. ignored FFmpeg 테스트 중 신규 전후 실측과 기존 2초 크로스페이드는 위와 같이 별도 실행했다. 기존 dead-code 경고 3건은 남는다.
  - `git diff --check` 및 증거 `SHA256SUMS` 검증 통과. 시작 시 경쟁 빌드가 없는 상태에서 레인별 offline Cargo 캐시를 재사용하고 빌드를 순차 실행했다. 클라우드 샌드박스 생성·외부 소스 다운로드·push·프로덕션·타 레인 소스 변경 없음.
- **한계(정직)**:
  - 실제 실측은 위 5조건의 stereo 합성 신호다. 44.1kHz, 다중 트랙 장시간, speed/freeze 조합, normalize/ducking 조합, 실제 브라우저/장치 청취는 이번 측정에서 재감사하지 않았다. 기존 비-ignored 관련 회귀 테스트는 전체 실행했다.
  - 1샘플 미만·길이 0·페이드인/아웃 중첩은 모델/그래프 단위 테스트로만 확인했다. 프리뷰 모델은 연속 시간이고 내보내기는 가장 가까운 48kHz 샘플(20.8µs)에 양자화되며 양수 길이에는 최소 1샘플을 적용한다. 실제 프리뷰 GainNode 갱신은 기존대로 애니메이션 프레임 단위다.
  - 리샘플링과 AAC 손실로 작은 수치 오차는 남는다. 변경한 것은 **오디오 페이드**뿐이며, 비디오 `fade_suffix()`의 짧은 페이드 임계값은 의도적으로 유지했다.

### 실결함 수정: 2ms 이하 비디오 알파 페이드가 내보내기에서 사라져 첫 프레임·짧은 자동 겹침이 불투명해지던 문제 (2027-01-02)

- **ea6 수확 / 작업 기준·보호 ref**:
  - 시작 HEAD **`93c1ea65b94d6e88cee39fd8c339250a02bdcd58`**(`ea6`, 짧은 오디오 페이드 48kHz 그리드 보존)이 로컬 `feat/clips-studio`와 GitHub 동명 브랜치에 이미 동일하게 반영돼 있음을 `git ls-remote --heads origin ...`으로 읽기 전용 확인했다. 기존 ea6 증거 `audio-short-fade/SHA256SUMS` **134개 전부 통과**, 기존 증거·커밋 무변경.
  - 작업 트리 `/mnt/ssd120/lane-fullmoon-studio`, `feat/clips-studio`에서 실제 결함 **1건**만 수정한다. 로컬 `release/client-1231-rc` **`d5495a15f93718896fb76d0906112365c840ef1c`** 불변. GitHub release는 작업 시작부터 **`465c0e8062dde14d79f9e079c0a48f6e1805ff02`**로 로컬과 달랐으며, 조회만 하고 어느 ref도 맞추거나 변경하지 않았다.
  - 로컬 커밋 1건으로 마감하며 push·운영 배포 없음. 최종 commit/parent·clean·로컬/원격 refs는 아래 증거의 `verification/commit.txt`, `verification/final-audit.json`, `verification/github-heads-*.txt`에 기록한다.
- **실결함 / 수정**:
  - 프리뷰 `transitionAlpha()` → `transformAt()`은 모든 양수 페이드에 알파를 곱하지만, Rust `RenderGraph::fade_suffix()`는 **`fade_in > 0.002` / `fade_out > 0.002`**만 방출했다. 따라서 1ms 페이드인 시작 프레임은 모델 알파 0인데 출력은 불투명이었고, 1ms 자동 겹침도 들어오는 클립이 겹침 시작 프레임에서 바로 불투명해졌다.
  - 두 조건을 `>0`으로 변경했다. FFmpeg duration의 마이크로초 격자에 맞춰 `st`/`d`를 소수 6자리로 출력하고, 양수 길이는 최소 **1µs**로 보장한다. 단순 조건 변경만으로 아주 작은 양수가 `d=0`으로 반올림되어 기본 25프레임 페이드가 되는 문제도 막는다. 길이 0은 기존 하드 컷 유지.
  - 변경 프로덕션 경로는 **비디오 알파 페이드 방출 함수 1개**뿐이다. 오디오의 48kHz `ss`/`ns`, normalize/ducking/limiter/AAC 트림, TS 모델·UI 무변경. 기존 2초 페이드 그래프 단언은 동등한 소수 6자리 표기로 갱신했다.
  - TS 계약 테스트와 Rust 비-ignored `positive_visual_fades_have_no_two_millisecond_dead_zone`를 추가했다. 1ns·10µs·1ms·2ms·50ms, 0 길이, 1ms 자동 겹침, 페이드인/아웃 중첩을 검사한다. 수정 전 TS **0 pass / 1 fail**, Rust **0 passed / 1 failed** → 수정 후 각각 **1 passed / 0 failed**.
- **실제 FFmpeg 전후 실측**: `/mnt/ssd120/evidence/fullmoon-studio/video-short-fade/` (`README.md`, `make-evidence.mjs`, `comparison.json`, `SHA256SUMS`).
  - 외부 미디어 없이 합성 초록·빨강·캔버스색 640×360@30 H.264 픽스처를 생성했다. 실제 TS 프로젝트·`presetToRenderRequest()`를 사용하고 `visualClipsAt()` + `transformAt()`의 알파 합성을 기준으로 삼았다. 네이티브 `render_core()` MP4·필터 그래프·ffprobe를 저장하고 **정수 프레임 인덱스**로 디코딩해 중앙 RGB 평균을 비교했다. 아래는 샘플 프레임 중 최대 RGB 채널 오차(0~255)다.

  | 조건 | 수정 전 | 수정 후 |
  | --- | ---: | ---: |
  | 명시적 1ms 페이드인(2ms 페이드아웃도 설정) | 241 | 3 |
  | 명시적 10µs 페이드인 | 241 | 3 |
  | 명시적 1ns 페이드인(내보내기 최소 1µs) | 241 | 3 |
  | 1ms 자동 겹침의 들어오는 첫 프레임 | 245 | 2 |
  | 길이 0 대조군 | 3 | 3 |
  | 프레임 격자에 맞는 100ms 대조군 | 3 | 3 |

  - 신규 ignored `video_short_fade_parity_evidence`: 원래 프로덕션 함수로 수정 전 **1 passed / 0 failed**(불일치 재현 성공), 수정 후 **1 passed / 0 failed**(전 6조건 RGB 허용 오차 ≤5). 전후 모델 오라클 동일, 0ms·100ms 대조군의 전체 디코딩 RGB 프레임도 **바이트 단위 동일**(`comparison.json`).
  - ea6의 기존 오디오 실측 5조건(48/8/96kHz 명시적 페이드, 1ms 자동 겹침, 50ms 대조군)을 **격리된 증거 경로**에서 다시 실행해 **1 passed / 0 failed**. 출력 48kHz PCM 5개가 ea6 증거와 **바이트 단위 동일**(`verification/ea6-pcm-unchanged.json`), 최대 PCM RMSE **0.000134493**, 최대 디코딩 AAC RMSE **0.000311411**. 원본 ea6 증거는 다시 SHA 검증했다.
  - 기존 2초 비주얼 자동 크로스페이드 실측도 격리 경로에서 **1 passed / 0 failed**, 최대 알파 오차 **0.00828730**(`long-crossfade-regression/auto-crossfade-video-short-fixed.json`).
- **전체 검증 / 신규 회귀 0건** (Haswell, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0; `verification/environment.txt`, `verification/gates.txt`):
  - `npm test` → **188 passed / 0 failed**.
  - `npx tsc --noEmit` → **통과**, 로그 0바이트.
  - `npm run build` → **통과**, `index-DekG1hSO.js` **501.34 kB / gzip 159.01 kB**(ea6와 동일). 기존 500kB 청크 경고 유지.
  - `cargo test --offline -j 2 studio` → **50 passed / 0 failed / 37 ignored**. 위 신규/기존 FFmpeg ignored 테스트들은 별도 실행했다. 기존 dead-code 경고 3건 유지.
  - `git diff --check`, 전후 비교 스크립트 통과. **상태 문서 갱신 전 SHA256SUMS 178개 전부 검증**, 커밋·최종 감사 파일 추가 뒤 manifest 재생성·재검증한다. 실행 로그는 자기 해시를 피하도록 증거 디렉터리 옆 `video-short-fade.SHA256SUMS-*.log`에 둔다.
  - 레인별 offline Cargo 캐시를 순차·저우선순위(`-j 2`)로 재사용했다. 샌드박스 생성/소스 업로드·외부 소스 다운로드 없음. 초기 진단 실패로 남은 본 테스트 전용 scratch 디렉터리는 정리했다. 브라우저·개발 서버·push·운영 배포·타 레인 소스 수정 없음.
- **한계 / 남겨 둔 기존 차이(정직)**:
  - 초기 50ms 대조군에서 FFmpeg의 기존 duration→프레임 양자화 차이도 관측됐다(모델 대비 최대 채널 오차 **78.33334**). 이는 이번 **≤2ms 방출 누락** 수정과 별개이며 고치지 않았다. 전후 디코딩 프레임은 바이트 단위 동일함을 확인했고 `exploratory-50ms/`, `comparison.json`에 원래 로그·측정값을 보존했다. “회귀 0건”은 이 기존 차이까지 해결했다는 뜻이 아니다.
  - 실제 브라우저/장치 프리뷰 E2E, 다른 FPS, 장시간/다중 트랙, 블러 배경·텍스트·스티커 픽셀 행렬은 측정하지 않았다. 공통 방출 함수를 사용하지만 이번 실측은 비디오 합성 픽스처 + 모델 계약이다.
  - 2ms 페이드아웃은 그래프/모델 계약으로만 검사했고, 최종 실측은 짧은 페이드인과 자동 겹침의 들어오는 첫 프레임을 검증한다. 자동 겹침의 나가는 클립을 캔버스색으로 둬 기존 소스 EOF 프레임 반올림과 들어오는 알파를 분리했다. 첫 시도에서 마지막 내보내기 프레임을 벗어난 샘플링 실패는 `pre-fix/harness-initial.log`에 남겼다. 소스 EOF 반올림 자체는 수정하지 않았다.
  - 양수 sub-µs 페이드는 1µs에 양자화되고 임의 sub-frame 시작점은 기존 PTS/프레임 격자 제약을 따른다. 이번 결과를 모든 연속 시간 페이드의 완전한 프레임 패리티로 확대 해석하지 않는다.

### 실결함 수정: 50ms 비디오 페이드의 프레임 수 반올림이 프리뷰의 연속 시간 알파와 달라지던 문제 (2027-01-02)

- **da8c38c 수확 / 범위·refs**:
  - 시작 clean HEAD **`da8c38c675900466a49cdb78079112a4aa05b82f`**, `/mnt/ssd120/lane-fullmoon-studio`, `feat/clips-studio`. 직전 `video-short-fade/SHA256SUMS` **188개 전부 통과**로 수확을 확인했다. GitHub는 읽기 전용 조회 시 feature **`93c1ea65b94d6e88cee39fd8c339250a02bdcd58`**여서 `da8c38c`까지 원격 반영됐다고 주장하지 않는다. 이번 작업도 **push·운영 배포 없음**.
  - 로컬 `release/client-1231-rc` **`d5495a15f93718896fb76d0906112365c840ef1c`** 불변. 작업 시작부터 별도 값인 GitHub release **`465c0e8062dde14d79f9e079c0a48f6e1805ff02`**도 조회만 했다. refs·commit/parent·clean·로컬 커밋 1건은 아래 `verification/final-audit.json`과 `commit.txt`에 최종 기록한다.
- **실결함 / 수정**:
  - TS `transitionAlpha()`는 초 단위로 페이드인·아웃을 계산해 곱하지만, FFmpeg `fade`는 램프 길이를 정수 프레임 수로 양자화한다. **30fps의 50ms는 1.5프레임인데 2프레임 램프가 되어**, 두 번째 출력 프레임 알파가 모델의 **2/3** 대신 **1/2**가 됐다. 마지막 부분 페이드아웃과 자동 겹침도 같은 이유로 달랐다. 직전 da8c38c에서 기록한 미해결 50ms 차이를 이번 **실결함 1건**으로 수정했다.
  - `RenderGraph::fade_suffix()`가 기존 키프레임 불투명도 경로와 같은 **`sendcmd` → 이름 있는 `colorchannelmixer` 알파 승수**를 생성하도록 변경했다. `setpts` 뒤 실제 타임라인 프레임 `frame / fps`에서 모델과 동일한 연속 시간 곱셈식을 계산한다. 키프레임 opacity와 블러 배경의 0.82는 별도 승수로 유지한다. 미디어·이미지·배경·텍스트/스티커의 공통 호출부는 명령 파일 쓰기 오류를 `Result`로 전파한다.
  - 각 프레임 값의 명령 시각은 직전 프레임과의 중간점으로 두어 소수점 반올림 때문에 다음 프레임으로 밀리지 않게 한다. 페이드 구간과 끝 경계만 샘플링하고 겹치는 구간은 정렬 집합으로 합친다. 따라서 10시간 클립도 60fps·양끝 5초 페이드에서 **최대 604개 명령**으로 제한되며, 중첩 페이드인/아웃은 덮어쓰기 대신 곱한다.
  - 길이 0은 명령 없는 기존 하드 컷, 1ns 등 양수 짧은 페이드는 실제 첫/다음 프레임의 알파를 직접 샘플링한다. FFmpeg `fade d=0` 경로 자체가 없어져 직전의 최소 1µs 보정은 더 이상 필요 없다. **오디오 48kHz 그리드·`build_audio_node()`·TS 모델·프리뷰 UI·normalize/ducking/limiter 무변경**(`verification/unchanged-paths.json`).
  - 신규 TS 계약 테스트는 수정 전 **0 pass / 1 fail**, 수정 후 **1 pass / 0 fail**(직전 짧은 비디오 페이드 계약도 함께 실행하면 **2 pass / 0 fail**). 신규 Rust 프레임 그리드 테스트는 수정 전 **0 passed / 1 failed**, 수정 후 통과. 30/60fps·0.2/0.21초 시작점의 명령을 실제 PTS에서 재생해 검사한다. 별도 신규 Rust 테스트는 10시간 클립의 파일 크기 상한·파일 쓰기 실패 전파를 검사한다. 기존 짧은 페이드·2초 크로스페이드 테스트도 문자열 표기 대신 실제 명령 알파를 검사하도록 갱신했다.
- **실제 FFmpeg 전후 실측**: `/mnt/ssd120/evidence/fullmoon-studio/visual-fade-frame-grid/` (`README.md`, `make-evidence.mjs`, `comparison.json`, `SHA256SUMS`).
  - 외부 미디어 없이 합성 초록/빨강 640×360@60 H.264와 PNG를 만들고, 실제 TS 프로젝트·`presetToRenderRequest()`를 사용했다. `visualClipsAt()` + `transformAt()`/`transitionAlpha()`의 합성을 기준으로, 네이티브 **`render_core()`**의 30/60fps MP4를 FFmpeg로 디코딩해 **12조건의 완전한 출력 프레임 253개씩**을 정수 인덱스로 비교했다(타임라인 끝을 걸치는 불완전 프레임 제외). 기준은 #070B1A 위 RGB 합성이며 허용 채널 오차는 5다. 그래프뿐 아니라 새로 생성한 `.cmd` 파일도 조건별로 저장했다.

  | 조건 | 수정 전 최대 RGB 채널 오차 | 수정 후 |
  | --- | ---: | ---: |
  | 명시적 50ms / 30fps | 78.333333 | 3.000000 |
  | 명시적 75ms / 30fps | 24.111111 | 3.000000 |
  | 0.21초 시작점의 50ms / 30fps | 29.533333 | 3.000000 |
  | 200ms 클립에 150ms 페이드인/아웃 중첩 | 40.777778 | 2.444445 |
  | 50ms 자동 겹침 | 136.222223 | 3.000000 |
  | 원클릭 50ms fade 전환 | 78.333333 | 3.000000 |
  | 키프레임 불투명도 × 50ms 페이드 | 61.288889 | 3.533334 |
  | PNG 이미지의 50ms 페이드 | 81.333334 | 2.333334 |
  | 블러 배경의 0.82 알파 × 50ms 페이드 | 66.613334 | 1.680000 |
  | 대조군: 50ms/60fps, 0ms/30fps, 100ms/30fps | 각각 3.000000 | 각각 3.000000 |

  - 신규 ignored `visual_fade_frame_grid_parity_evidence`는 원래 프로덕션 코드로 수정 전 **1 passed / 0 failed**(비대조군 불일치 재현), 수정 후 **1 passed / 0 failed**(전 12조건 허용 오차 이내). 전후 **모델 오라클 동일**, 대조군 3개의 전체 디코딩 RGB 프레임은 **바이트 단위 동일**(`comparison.json`).
  - 직전 da8c38c의 짧은 비디오 페이드 6조건도 격리된 증거 경로에서 **1 passed / 0 failed**, 최대 RGB 오차 **3**. ea6의 짧은 오디오 5조건(48/8/96kHz 명시적 페이드·1ms 자동 겹침·50ms 대조군)은 **1 passed / 0 failed**, **48kHz PCM 5개가 원본과 바이트 단위 동일**, 최대 PCM RMSE **0.000134493**, 디코딩 AAC RMSE **0.000311411**. 원본 증거는 각각 SHA 188개/134개를 다시 검증해 무변경을 확인했다.
  - 기존 **2초 텍스트 자동 크로스페이드** 실측도 격리 경로에서 **1 passed / 0 failed**, 최대 알파 오차 **0.005524862**. 기존 증거·출력 목적지는 덮어쓰지 않았다(`regressions/`, `long-crossfade-regression/`).
- **전체 검증 / 신규 회귀 0건** (`verification/environment.txt`, `gates.txt`; Haswell, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0):
  - `npm test` → **189 passed / 0 failed**.
  - `npx tsc --noEmit` → **통과**, 로그 0바이트.
  - `npm run build` → **통과**, `index-DekG1hSO.js` **501.34 kB / gzip 159.01 kB**, 이전과 동일. 기존 500kB 청크 경고 유지.
  - `cargo test --offline -j 2 studio` → **52 passed / 0 failed / 38 ignored**. 신규/기존 FFmpeg ignored 테스트는 위처럼 별도 실행했다. 기존 dead-code 경고 3건 유지.
  - `git diff --check`와 전후 비교 스크립트 통과. **상태 문서 갱신 전 증거 SHA256SUMS 288개 전부 통과**. 상태 문서·commit·최종 감사 파일 추가 뒤 manifest 재생성·재검증한다. 해시 검증 로그는 자기 해시를 피하도록 증거 디렉터리 옆 `visual-fade-frame-grid.SHA256SUMS-*.log`에 둔다.
  - 레인별 offline 캐시·`-j 2`·저우선순위 순차 빌드/테스트를 사용했다. 다른 레인의 독립 작업이 있어 호스트 독점이라고 주장하지 않는다. 클라우드 샌드박스 생성·소스/비밀 업로드·외부 소스 다운로드·개발 서버·운영 배포·push·타 레인 소스 수정 없음. 실패한 신규 red 테스트의 전용 scratch는 정리했다.
- **한계 / 진단 기록(정직)**:
  - 첫 블러 배경 픽스처가 이미지의 기본 Ken Burns 키프레임을 유지해 scale/position을 덮어쓰고 전경이 측정 영역을 가렸다. 초기 결과와 요청·그래프·영상은 `initial-fixture-diagnostic/`에 보존했다. 해당 키를 명시적으로 비운 뒤 **전후 12조건을 모두 재실행**했으며 최종 행렬에는 예외나 완화된 허용 오차가 없다.
  - 실제 브라우저/장치 청취·재생 E2E, 임의 FPS, speed/freeze 조합, 소스 EOF 프레임 반올림, 장시간 다중 트랙 성능은 이번 실측 대상이 아니다. 10시간 테스트는 명령 파일 크기 검사이지 10시간 영상 처리량 측정이 아니다.
  - 50ms 픽셀 행렬은 미디어·이미지·배경이며, 텍스트/스티커는 같은 방출 함수와 네이티브 계약·기존 2초 텍스트 크로스페이드 실측으로 확인했다. 새 50ms 글리프 래스터 행렬은 수행하지 않았다. 기존 PTS/enable 경계와 키프레임 opacity의 1800샘플 상한은 변경하지 않았다. 알파 소수 6자리·8-bit 색 변환/인코딩 잔여 오차는 남는다.

### 실결함 수정: 짧은 소스 구간의 속도 변경·EOF 반올림으로 프리즈 영상까지 사라지던 문제 (2027-01-02)

- **이전 시각 페이드 수확 / GitHub·보호 ref 확인**:
  - 시작 HEAD **`a0c5961bc5a336f87d1fbfaca0138ec076e817c3`**(출력 프레임 그리드 정합)과 그 선행 **`da8c38c675900466a49cdb78079112a4aa05b82f`**(sub-2ms 시각 페이드 보존)을 확인했다. 작업 시작·마감 전 `git ls-remote`에서 GitHub `feat/clips-studio`가 **a0c5961**로 동일하며, da8c38c도 그 조상임을 읽기 전용 확인했다. 이전 `video-short-fade/SHA256SUMS` **188개**, `visual-fade-frame-grid/SHA256SUMS` **299개**를 시작·검증 후 각각 재검증해 모두 통과했다. 기존 두 증거 묶음 무변경.
  - `/mnt/ssd120/lane-fullmoon-studio`, `feat/clips-studio`에서 **실제 결함 1건**만 수정했다. 로컬 `release/client-1231-rc` **`d5495a15f93718896fb76d0906112365c840ef1c`** 불변. GitHub release는 시작부터 별도 SHA **`465c0e8062dde14d79f9e079c0a48f6e1805ff02`**였으며, 어느 ref도 동기화·수정하지 않는다.
  - 로컬 커밋 1건으로 마감하며 **push·운영 배포 없음**. 최종 commit/parent·clean·로컬/원격 refs는 아래 증거의 `verification/commit.txt`, `verification/final-audit.json`, `verification/github-heads-*.txt`에 남긴다.
- **실결함 / 최종 수정**:
  - 프리뷰 `previewSourceTarget()`은 짧은 양수 소스 구간의 마지막 영상을 프리즈 동안 유지한다. 반면 기존 Rust 그래프는 `trim → setpts/speed → fps → tpad` 순서라, **60fps 소스 50ms / 4× / 400ms 프리즈 / 24·30fps 출력**에서 `fps`의 EOF 반올림으로 프레임이 **0개**가 됐다. 뒤의 `tpad`는 복제할 프레임이 없어 프리즈 전체도 캔버스색으로 내보냈다.
  - 최종 그래프는 **`소스 trim → tpad(stop_duration=clip_duration×speed) → setpts/speed → fps → clip_duration trim`**이다. 실제 선택 소스의 마지막 디코드 프레임을 **소스 시간**에서 먼저 보존하고, 최종 `trim`으로 요청 길이를 유지한다. 무한 패딩이 아닌 유한 안전 여유이며, 소스 trim 뒤에 복제하므로 out-point 이후 원본 프레임을 더 소비하지 않는다.
  - 메타데이터 기반 `video_tail_hold_seconds()`는 이 일반 EOF 보존 경로에 흡수했다. 기존 오디오 overhang 단위 테스트는 offset·속도·누락된 video duration을 포함한 **16개 렌더 그래프 조합**으로 바꿨다. 기존 실제 audio-overhang 렌더도 전체 studio suite에서 재통과했다.
  - 새 Rust 비-ignored `source_eof_padding_precedes_fps_and_covers_the_clip`는 소스 5/30/60fps × 출력 24/30/60fps × 0.25/1/2/4× **36조합**에서 padding 위치·소스 시간 환산·최종 trim을 검사한다. TS 계약 테스트도 추가했다. 수정 전 TS **0 pass / 1 fail**, Rust **0 passed / 1 failed** → 최종 전체 실행에서 모두 통과.
  - 이미지·프리즈 전용 경로와 프리뷰/UI·프로젝트 정규화·소스 seek 정합·오디오 처리·시각 페이드 명령·opacity 함수는 무변경이다(`verification/unchanged-paths.json`). JS/CSS 빌드 산출물 **7개도 기존과 바이트 동일**하다(`dist-identical.log`).
- **실제 FFmpeg 전후 실측**: `/mnt/ssd120/evidence/fullmoon-studio/source-eof-frame/` (`README.md`, `make-evidence.mjs`, `comparison.json`, `SHA256SUMS`).
  - 외부 미디어 없이 합성 640×360 H.264 5/30/60fps를 생성했다. 선택 구간은 빨강, 이후 구간은 초록으로 구분했다. 실제 TS 프로젝트·`presetToRenderRequest()`·`previewSourceTarget()`·알파 모델을 oracle로 삼고, 프로덕션 `render_core()` MP4·그래프·명령 파일·ffprobe를 저장했다. **정수 출력 프레임 인덱스**의 중앙 RGB 평균을 비교했다. 아래는 RGB 최대 채널 오차(0~255), 허용치는 전후 동일한 **5**다.

  | 조건 | 수정 전 | 수정 후 |
  | --- | ---: | ---: |
  | 50ms 소스 / 4× / 30fps / 400ms 프리즈 | 249 | 3 |
  | 동일 소스 / 4× / 24fps | 249 | 3 |
  | 100ms 소스 in-point 오프셋 / 4× / 30fps | 249 | 3 |
  | 블러 배경 / 작은 전경을 중앙 측정 영역 밖으로 이동 | 204.36 | 1 |
  | 50ms 시각 페이드 결합 / 4× / 30fps | 249 | 3 |
  | 60fps 출력·2× 짧은 소스·1×·0.25×·5fps 소스·프리즈 없음·프리즈 전용, 7조건 | 3 | 3 |

  - 총 **12조건**, 수정 전 불일치 **5건 → 수정 후 0건**. 신규 ignored `source_eof_frame_parity_evidence`는 pre-fix에서 실제 차이 재현, post-fix에서 12조건 전부 일치를 요구하며 각각 **1 passed / 0 failed**. 전후 oracle·샘플 수·대조군을 비교하는 `compare-evidence.py`도 통과했다.
  - 이전 **출력 프레임 격자 시각 페이드 12조건**, **sub-2ms 시각 페이드 6조건**, **48kHz 짧은 오디오 페이드 5조건**, **프리즈 전용**, **2초 자동 크로스페이드** FFmpeg 회귀를 신규 `regressions/` 아래에서 격리 재실행해 모두 통과했다. 기존 목적지·이전 증거는 덮어쓰지 않았다.
- **전체 검증 / 신규 회귀 0건** (`verification/environment.txt`, `gates.txt`; 최종 게이트 2027-01-02 23:03~23:05 KST, Haswell, FFmpeg 7.1.5, Node v22.23.5, Rust/Cargo 1.100.0):
  - `npm test` → **190 passed / 0 failed**.
  - `npx tsc --noEmit` → **통과**, 로그 0바이트.
  - `npm run build` → **통과**, `index-DekG1hSO.js` **501.34 kB / gzip 159.01 kB**, 기존 산출물과 동일. 기존 500kB 청크 경고 유지.
  - `cargo test --offline -j 2 studio` → **53 passed / 0 failed / 39 ignored**. 관련 ignored FFmpeg 테스트 6개는 위처럼 별도 실행했다. 기존 dead-code 경고 3건 유지.
  - `git diff --check`·전후 비교·기존 두 SHA manifest 재검증 통과. **상태 문서 갱신 전 신규 증거 SHA256SUMS 422개 전부 통과**. 상태 문서·commit·최종 감사 파일 추가 후 manifest를 재생성·재검증한다. 해시 검증 로그/receipt는 자기 해시를 피하도록 증거 디렉터리 옆 `source-eof-frame.SHA256SUMS-*.log/json`에 둔다.
  - 레인별 워밍 캐시·offline·`-j 2`·저우선순위 순차 실행을 사용했다. 호스트 독점을 주장하지 않는다. 클라우드 샌드박스 생성·소스/비밀 업로드·외부 소스 다운로드·개발 서버·push·운영 배포·타 레인 소스 수정 없음. 실패한 신규 red 테스트의 전용 scratch를 정리했다.
- **한계 / 폐기한 초기안(정직)**:
  - 첫 후보인 `trim → setpts → tpad → fps`도 실제 검증에서 실패했다. FFmpeg 7.1.5의 `setpts` 뒤 frame-rate metadata가 **60/1 → 1/0**이 되어 duration 기반 `tpad`가 복제하지 않는 것을 `showinfo`로 확인했다. 초기 요청·그래프·영상·실패 결과·진단 로그를 `initial-pad-after-setpts-diagnostic/`에 보존했고, 최종 수정은 `tpad`를 **setpts 앞으로** 옮긴 뒤 12조건과 전체 게이트를 다시 실행한 것이다. 허용 오차나 oracle을 완화하지 않았다.
  - 이번 실측은 **완전한 출력 프레임**과 균일색 선택 소스의 EOF/프리즈 보존이다. 실제 브라우저 재생·seek E2E, VFR, 비영점 소스 start_time, 서로 다른 FPS에서 움직이는 영상의 프레임 선택 정합, 임의 FPS·부분 마지막 프레임/전역 PTS 경계, 장시간 성능은 이번에 재감사하지 않았다. 기존 전역 PTS/enable 경계와 키프레임 opacity 샘플 상한은 변경하지 않았다. 색 변환·8-bit H.264 잔여 오차는 남는다.

### 실결함 수정: 부분 마지막 프레임의 trim·출력 길이 반올림으로 프리뷰에 보이는 끝 프레임이 누락되던 문제 + 1280×800 UI 증빙 (2027-01-02~03 KST)

- **842860c 수확 / 작업 경계·보호 ref**:
  - 기준 HEAD **`842860cea8c2d96af70370fb90ea3980d3544b1b`**(retimed source EOF 프레임 보존), 시작 `feat/clips-studio`·clean을 확인했다. 이전 `source-eof-frame/SHA256SUMS` **431개를 시작·검증 후 재검증해 모두 통과**했다. 이전 커밋·증거 무변경.
  - GitHub feature는 시작 시 **a0c5961**이었으나 작업 중 외부에서 **842860c**로 전진한 것을 마감 전 `git ls-remote`로 확인했다. 이 작업은 읽기 전용 조회만 했으며 **push하지 않았다**(`verification/github-observation.json`). 기준 842860c의 GitHub 수확도 최종 확인됐다.
  - 로컬 `release/client-1231-rc` **`d5495a15f93718896fb76d0906112365c840ef1c`**, 원격 release의 기존 별도 SHA **`465c0e8062dde14d79f9e079c0a48f6e1805ff02`** 모두 불변. `/mnt/ssd120/lane-fullmoon-studio`의 새 로컬 커밋 **1건**으로 마감하며 **push·운영 배포 금지 준수**. 최종 commit/parent·clean·ref는 아래 `verification/commit.txt`, `final-audit.json`에 남긴다.
- **실제 결함 1건 / 수정**:
  - TS 프리뷰는 `[start,end)` 안의 시각을 활성화한다. 하지만 FFmpeg의 비디오 `trim=duration`과 출력 `-t`는 end를 해당 timebase의 가까운 프레임 tick으로 반올림해, **270ms 클립의 마지막 유효 PTS를 버렸다**. 실제 30fps는 **8/9**, 60fps는 **16/17**프레임으로 내보냈다. 합성 canvas·graphic source의 소수 3자리 duration도 sub-ms 부분 꼬리를 없앨 수 있었다.
  - 공통 **`visual_frame_count(duration,fps)=ceil(duration×fps)`**로 `[0,duration)`에 시작 PTS가 속하는 프레임 수를 계산한다. 영상·이미지의 최종 trim, canvas·blend carrier·graphic source를 **`trim=end_frame=N`**으로 제한하고, 최종 출력도 **`-frames:v N` + `-t N/fps`(소수 9자리)**로 일치시킨다. 두 곳 중 한 곳만 고쳐 다른 경계에서 다시 누락되는 것을 막는다.
  - **마지막 비디오 프레임은 정상 CFR 한 간격을 유지**하므로 컨테이너/영상 duration이 원래 프로젝트보다 **1프레임 미만 길어질 수 있다**. 오디오 그래프를 그 길이로 늘리지 않는다. 실제 모든 전후 출력의 오디오 duration은 TS total에 대해 **1.1ms 이내**였고, 400.1ms 꼬리도 확인했다. 오디오 처리·코덱/비트레이트/상한 선택·seek·fade/opacity·chroma math·TS 모델·UI는 무변경이다(`unchanged-paths.json`).
  - 새 Rust 비-ignored 계약은 24/30/60fps × 6 duration × 영상/이미지 **36조합**과 각 조합의 H.264/HEVC/AV1 출력 인자 **108검사**를 통과했다. TS 계약 추가, 기존 EOF 테스트의 최종 trim 표기만 동등한 frame count로 갱신했다. 수정 전 TS **0/1**, Rust **0/1** 예상 red → 최종 전체 실행에서 모두 green.
- **실제 FFmpeg 전후 실측**: `/mnt/ssd120/evidence/fullmoon-studio/partial-last-frame/` (`README.md`, `make-evidence.mjs`, `comparison.json`, `SHA256SUMS`).
  - 외부 미디어 없이 합성 빨강 640×360 H.264/PNG를 만들었다. 실제 TS `presetToRenderRequest()`·`visualClipsAt()`·`transformAt()`의 **부분 마지막 프레임을 포함한 모든 `frame/fps < total`**을 oracle로 삼았다. 프로덕션 `render_core()` MP4·그래프·명령 파일·ffprobe·RGB 실측을 저장했다. 4K도 실제 해상도로 렌더하며 디코딩 시 중앙 64×64를 crop해 메모리만 제한했다.

  | 실제 출력 조건 | 수정 전 프레임 | 수정 후 프레임 |
  | --- | ---: | ---: |
  | 270ms 영상·이미지 @30fps, 영상 2×+opacity 키프레임, 이미지 50ms fade·chroma, HEVC·AV1 | 각 8/9 | 각 9/9 |
  | 270ms 영상 @60fps | 16/17 | 17/17 |
  | 210ms 이미지 @24fps | 5/6 | 6/6 |
  | YouTube 1080p60 **1920×1080**, 4K60 **3840×2160**, Shorts **1080×1920@60** | 각 16/17 | 각 17/17 |
  | Discord 8MB **1280×720@30**, 25MB **1920×1080@30** | 각 8/9 | 각 9/9 |
  | 정수 프레임 경계·반올림 상승·긴 정수 대조군 3조건 | 9/9·9/9·30/30 | 동일 |

  - 전후 **17조건에서 누락 14건 → 0건**, 최종 추가 **4조건 포함 21조건 모두 통과**. 추가 조건은 긴 타임라인 내부의 영상·이미지 클립 끝, 정수 end 배타 경계, **400.1ms total의 0.1ms 꼬리(13/13)**다. 최종 RGB 최대 채널 오차 **3.866667 이하 / 허용 6**, 전후 동일 oracle·허용치를 유지했다. baseline의 `actualRgb:null`/delta 255는 **누락 프레임 sentinel**이지 RGB 실측값으로 주장하지 않는다.
  - 실제 코덱·해상도·fps·파일 크기를 ffprobe/bytes로 확인했다. **Discord 두 출력 모두 2-pass**와 각 상한 검사를 통과했다. 각 프레임의 실제 PTS를 ffprobe `-show_frames`로 별도 확인해 **index/fps와 10µs 이내**, 전후 모든 audio duration도 위 허용치 이내임을 검사했다(`*.frames.json`, `compare-evidence.py`).
  - 신규 ignored FFmpeg harness와 기존 **source EOF 12조건·프레임 격자 fade 12조건·sub-2ms 시각 fade 6조건·48kHz 오디오 fade 5조건·2초 텍스트 자동 크로스페이드**를 신규 `regressions/` 아래 격리 실행해 모두 통과했다. 이전 증거·출력은 덮어쓰지 않았다.
- **Headless Chromium 시각 증빙 / 잔여 프로세스 0개**:
  - 요청 경로 **`/mnt/ssd120/evidence/fullmoon-studio/studio-ui-audit.png`**에 **1280×800, DPR 1** PNG 저장, 실제 이미지 확인 완료. 미디어 bin·프리뷰·Inspector·transport·timeline이 보이는 **Studio 메인 화면 1장**, modal 없음. SHA256 **`0ec9c3bcdffe5bedd626caa9b8ccf1c81a3e2f59ab69bf847bf5524ea9ab7849`**.
  - **HeadlessChrome 159.0.8154.112**, 최종 production build를 loopback Vite preview로 열었다. `?studio=stress`의 일회용 64트랙/256클립·웹 mock core 화면이며, 네이티브 Tauri/실미디어 playback이라고 주장하지 않는다. 페이지 오류 **0**, 콘솔 오류 **0**. UI DOM·viewport·브라우저 버전·프로세스 PID는 `ui-audit.json`/`screenshot-receipt.json`에 기록했다.
  - 캡처 스크립트 `finally`에서 Chromium과 Vite를 종료했다. 독립 `ps` 재검사 **Chromium/Vite 0개**, 소유 PID의 `/proc`도 모두 없어짐(`process-audit.json`). 타 레인 프로세스는 종료하지 않았다. `SHA256SUMS`는 복사본만이 아니라 **`../studio-ui-audit.png`로 요청한 실제 파일**을 검증한다.
- **전체 검증 / 신규 회귀 0건** (최종 게이트 **2027-01-03 00:01~00:07 KST**, `verification/gates.txt`, `environment.txt`):
  - `npm test` **191 passed / 0 failed**.
  - `npx tsc --noEmit` **통과**, 로그 0바이트.
  - `npm run build` **통과**, `index-DekG1hSO.js` **501.34 kB / gzip 159.01 kB**. JS/CSS **7개 바이트 동일**. 기존 500kB 청크 경고 유지.
  - `cargo test --offline -j 2 studio` **54 passed / 0 failed / 40 ignored**. 관련 ignored FFmpeg 6개는 별도 실행했다. 기존 dead-code 경고 3개 유지.
  - `git diff --check`·전후 PTS/audio 비교·이전 431개 SHA 재검증 통과. **상태 문서 갱신 전 신규 manifest 507개 전부 통과(실제 스크린샷 포함)**. commit/status/final audit 추가 뒤 manifest 재생성·최종 검증하며, 자기 해시를 피하도록 로그/receipt는 디렉터리 옆 `partial-last-frame.SHA256SUMS-*.log/json`에 둔다.
  - 순차·저우선순위·워밍 레인 캐시·offline Cargo `-j 2`를 사용했다. 타 레인의 독립 빌드는 존재하며 호스트 독점을 주장하지 않는다. 클라우드/비밀/소스 업로드·외부 소스 다운로드·운영 배포·push 없음. 신규 red 테스트 전용 scratch만 정리했다.
- **한계·진단 기록(정직)**:
  - 첫 native 계약이 이미지 입력의 `-t`를 출력 `-t`로 잘못 골라 실패했다. `position`을 마지막 출력 인자를 고르는 `rposition`으로 고치고 최종 계약·전체 suite를 재실행했다. 프로덕션 동작·허용치 변경 없음. 진단 로그 보존.
  - 첫 캡처 preflight가 `earlyoom` 인자 속 browser regex를 실제 Chromium으로 오인해 브라우저를 띄우기 **전에** 중단했다. 실제 process comm/path로 검사하도록 수정해 재실행했고 캡처·독립 종료 감사를 통과했다. 초기 runner/gate/log와 설명도 보존했다. 제품 테스트 실패를 숨긴 것이 아니다.
  - 코덱×프리셋 전체 교차곱, 장시간 4K·상한 근접 복잡 영상 화질/비트레이트, VFR/비영점 start_time·임의 clip-start PTS 정합, 실제 브라우저 재생 E2E는 이번 대상이 아니다. 새 graphic/blend source의 정책은 공통 frame count와 기존 텍스트 크로스페이드로 확인했으나 부분 프레임 글리프/블렌드 전체 픽셀 행렬은 수행하지 않았다. 기존 global overlay enable의 임의 offset 경계를 해결했다고 확대 주장하지 않는다.
