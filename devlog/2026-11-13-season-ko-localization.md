# Korean season UI localization — 2026-11-13

Scope: client-owned season UI only, on top of the existing RC1 working tree. No
commit, push, merge, tag, release, protocol or gameplay change; published
v0.4.0 at `8095a4a` untouched.

- SeasonScreen/MissionBoard/TrackBoard/SeasonPending/SeasonCopy no longer spell
  player-facing English: every client-owned phrase (tabs, captions, statuses,
  closed/pending/error/problem states, actions, Plus page, foot, mission HUD
  note) is a `fullmoon.season.*` lang key resolved at render time via
  `I18n`, with server-owned strings, currency labels and countdown text passed
  through unchanged.
- `SeasonCopy` gained a `Words` lookup parameter; the pure formatter stays
  deterministic — tests hand in lang tables parsed from the real
  `en_us.json`/`ko_kr.json` resources, no mutable global language state.
- Added ~68 season keys to both lang files (Korean values in the file's
  friendly 해요체, enforced by the existing KoreanToneTest), translated the four
  previously English `fullmoon.season.hint.*` values in ko_kr, and restored the
  three casino subtitle keys missing from en_us (`sounds.json` references them)
  so both files hold identical key sets.
- New SeasonWordsTest: en/ko key parity, Korean resolution for all season keys,
  English fallback and unknown-key behavior, and a source scan that fails if
  the season renderer reintroduces user-visible English literals or an
  unresolved lang key. SeasonCopyTest/SeasonSampleTest/SeasonPending tests
  updated accordingly (512 mod tests total, none skipped).
- Screenshots cover Rewards/Missions/Level/To next level/To claim/Claim all/
  Free/Plus/NOW/Balance/None/Claimed; fixtures' `SeasonMissionHud.java` (hud/)
  is outside this task's allowed edits, so its two hardcoded captions
  ("Level", "No tracked mission") remain for a follow-up in hud scope. The HUD
  element name "시즌 미션" is already Korean. SkinMenu 3-stage icons left as
  informational previews; stage/cosmetic art untouched.
- Gates (full logs in evidence/gates-20261113/client-localization/):
  `./gradlew build check jacocoTestReport --rerun-tasks --no-build-cache
  --max-workers=1` exit 0, 512 tests, 0 failures/errors/skipped, no code
  warnings; `npm test` exit 0 (86 pass); `npm run build` exit 0 (existing
  >500 kB chunk advisory; ESLint remains unconfigured and was not run);
  `cargo test --workspace` exit 0 (133 passed, 1 external-auth ignored);
  `cargo clippy --workspace --all-targets --all-features -- -D warnings` exit 0;
  `cargo fmt --all -- --check` exit 0. No SSH, production, staging or commit.
- Built artifact for coordinator real-account verification:
  `i3/mod/build/libs/fullmoon-client-3.3.0.jar`
  SHA256 `ed355e6bde26ac328e5f789c9c954ab44f8bad79b65a536827a559eee8b69128`.
  Launcher/Rust sources untouched by this task, so their gates are confirmations only.
