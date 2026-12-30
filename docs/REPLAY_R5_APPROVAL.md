# Replay Studio R5 — 별도 통합 승인 절차

- 상태: **R5 구현·검증 완료**, 통합 승인 대기 (초안)
- 작업 레인: `/mnt/ssd240/lane-fullmoon-replay` · 브랜치 `feat/clips-replaymod-studio`
- 격리: 12/31 릴리즈(`release/client-1231-rc`), 메인 저장소, 타 레인, 프로덕션, `push`는 이 절차가 자동으로 수행하지 않는다.
- 증거: `/mnt/ssd240/evidence/fullmoon-replay/r5/` (`R5_GATE.md`, `SHA256SUMS`)

## 1. 원칙

1. R5 결과는 이 기능 브랜치에만 로컬 커밋한다. 승인 전에는 `main`, `release/client-1231-rc`, 다른 레인 worktree, 원격 저장소를 건드리지 않는다.
2. 12/31 릴리즈와는 **별도 일정·별도 승인**으로만 통합한다. 릴리즈 노트 초안은 [`REPLAY_RELEASE_NOTES.md`](REPLAY_RELEASE_NOTES.md)에 분리해 둔다.
3. 승인 근거는 아래 표의 증거 파일과 재실행 가능한 명령이어야 하며, 요약만으로 대체하지 않는다.
4. 사용자 데이터(`.mcpr`)는 첫 편집 전 원본을 `<파일명>.mcpr.bak`으로 보존하고, 모든 쓰기는 임시 파일 검증 후 원자적 교체로만 수행한다.

## 2. 승인 전 필수 증거

| 항목 | 증거 | 상태 |
| --- | --- | --- |
| Rust 무결성·성능·호환·복구 테스트 | `log-cargo-replaymod.txt`, `cargo-replaymod.exit` | PASS |
| 대용량 `.mcpr` 실측(512MB) | `performance.json`, `log-cargo-replaymod.txt` | PASS |
| ReplayMod 1.16–1.21.x 호환 매트릭스(8버전) | `compatibility-matrix.json` | PASS |
| 손상·읽기 전용·디스크 부족·동시 편집·백업 복구(12시나리오) | `recovery-scenarios.json` | PASS |
| UI 접근성·키보드·스크린리더·대비·대형 라이브러리(28/28) | `r5-ui-audit.json`, `shots/*.png`, `log-r5-ui.txt` | PASS |
| 전체 빌드 게이트 (`gradle`, `cargo`, `npm test`, `tsc`, `npm run build`) | 각 `log-*.txt`, `*.exit` | PASS |
| 증거 무결성 | `SHA256SUMS` | PASS |
| 테스트용 Vite/Chromium/FFmpeg 잔여 프로세스 0 | `process-cleanup.txt` | PASS |

재실행 명령:

```bash
cd /mnt/ssd240/lane-fullmoon-replay/launcher/src-tauri
CARGO_TARGET_DIR=/mnt/ssd240/build/fullmoon-replay/cargo-target \
  cargo test --offline -j 2 replaymod

cd /mnt/ssd240/lane-fullmoon-replay/pinion-mod
./gradlew --offline test

cd /mnt/ssd240/lane-fullmoon-replay/launcher
npm test
npx tsc --noEmit
npm run build
```

## 3. 플랫폼 검증 상태

| 플랫폼 | 코드 경로 | 실측 상태 |
| --- | --- | --- |
| Linux x86_64 | `rename(2)` 원자적 교체, 읽기 전용 디렉터리/파일, 열린 핸들, 동시 편집 | **실측 완료** (R5 게이트) |
| Windows | `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` + 공유 위반/액세스 거부 한정 재시도(`replace_with_retry` 단위 테스트) | 실기 스모크는 Windows 머신에서 **별도 승인 후** 수행 |
| macOS | Unix `rename(2)` 경로 + 동일한 백업·복구 계약 | 실기 스모크는 macOS 머신에서 **별도 승인 후** 수행 |

Windows·macOS 실기 스모크 없이 릴리즈 브랜치에 병합하지 않는다. 실기 스모크 항목:

- 게임/ReplayMod가 파일을 잠근 상태에서의 원자적 교체와 사용자 문구 확인
- `.bak` 생성·복구 후 원본 바이트 SHA-256 일치 확인
- 실행 중 앱 재시작 후 목록·썸네일·하이라이트 상태 확인

## 4. 승인 체크리스트

- [ ] 기능 오너: R5 범위·ko/en 문구·UX 승인
- [ ] QA: Linux R5 게이트 재실행 PASS 및 `SHA256SUMS` 검증
- [ ] Windows 스모크 담당: 실기 결과 첨부
- [ ] macOS 스모크 담당: 실기 결과 첨부
- [ ] 릴리즈 매니저: 12/31 릴리즈와 분리된 별도 일정·브랜치 확인
- [ ] 데이터 안전: `.bak` 보존·복구·읽기 전용 시나리오 확인
- [ ] 보안: 경로 탈출·ZIP bomb·심볼릭 링크·압축률 방어 회귀 없음 확인

## 5. 롤백 계획

- 기능 커밋 범위(`4eb1656..HEAD`)를 이 브랜치에서 `git revert`한다. `release/client-1231-rc`에는 자동 반영되지 않는다.
- 사용자 데이터는 되돌리지 않는다. 각 리플레이의 `<파일명>.mcpr.bak`이 최초 원본이므로 필요 시 사용자가 "원래 카메라로 되돌리기"를 실행하거나 `.bak`을 복원할 수 있다.
- R5 기능 중 성능 캐시만 문제가 되면 편집·복구 경로가 이미 `invalidate_summary_cache`로 캐시를 비우므로 데이터 안전에는 영향이 없다. 전체 롤백은 위 revert를 따른다.
