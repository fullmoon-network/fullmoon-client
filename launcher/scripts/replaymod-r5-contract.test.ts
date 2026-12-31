/* R5 Replay Studio completion contract.
 *
 * Pins the R5 reliability/performance/a11y surface so later edits cannot drop
 * the summary cache, the 1.16–1.21 compatibility matrix, recovery scenarios,
 * the keyboard/screen-reader wiring, or the separate approval path.
 */
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";
import ko from "../src/i18n/ko.ts";
import en from "../src/i18n/en.ts";

const source = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const replayRs = source("src-tauri/src/replaymod.rs");
const replayUi = source("src/screens/Replay.tsx");
const replayCss = source("src/styles/replay.css");
const mock = source("src/core/mockCore.ts");
const packageJson = JSON.parse(source("package.json")) as { scripts: Record<string, string> };
const design = source("../docs/REPLAYMOD_STUDIO.md");
const status = source("../REPLAY_STATUS.md");
const approval = source("../docs/REPLAY_R5_APPROVAL.md");
const releaseNotes = source("../docs/REPLAY_RELEASE_NOTES.md");

type Dict = Record<string, unknown>;

function flatten(node: unknown, prefix: string, out: Record<string, string> = {}): Record<string, string> {
  if (typeof node === "string") out[prefix] = node;
  else if (node && typeof node === "object") {
    for (const [key, value] of Object.entries(node as Dict)) {
      flatten(value, prefix ? `${prefix}.${key}` : key, out);
    }
  }
  return out;
}

function placeholders(text: string): string[] {
  return [...text.matchAll(/\{([a-zA-Z0-9_]+)\}/g)].map((match) => match[1]).sort();
}

test("Rust core keeps the R5 summary cache, large-file path and recovery tests", () => {
  for (const required of [
    "const SUMMARY_CACHE_CAPACITY: usize = 1024;",
    "fn summarize_media_cached(",
    "fn summarize_media_uncached(",
    "fn invalidate_summary_cache(",
    "fn write_rewritten_zip_into<W: Write + Seek>(",
    "struct FaultySink",
    "FULLMOON_R5_EVIDENCE",
    "FULLMOON_R5_LARGE_MB",
    "r5_summary_cache_avoids_repeated_archive_reads_and_refreshes_after_edits",
    "r5_compatibility_matrix_covers_1_16_through_1_21_and_legacy_thumbnail",
    "r5_recovery_corrupt_readonly_diskfull_and_backup_are_contained",
    "r5_concurrent_edits_serialize_and_keep_a_valid_lossless_archive",
    "r5_open_handle_during_edit_keeps_the_old_inode_and_the_new_file_valid",
    "r5_large_mcpr_discovery_and_edit_stay_responsive_and_bounded",
  ]) {
    assert.ok(replayRs.includes(required), `replaymod.rs is missing ${required}`);
  }
  assert.ok(
    (replayRs.match(/invalidate_summary_cache\(/g) ?? []).length >= 3,
    "edits and restores must invalidate the summary cache",
  );
  assert.match(replayRs, /raw_copy_file/);
  assert.match(replayRs, /replace_prepared/);
  assert.match(replayRs, /THUMB_LEGACY_MAGIC/);
  assert.match(replayRs, /"1\.16\.5"[\s\S]*"1\.21\.1"[\s\S]*"1\.21\.4"/);
});

test("R5 Replay UI keeps keyboard, screen-reader and reduced-motion affordances", () => {
  assert.match(replayUi, /data-replay-sr-status/);
  assert.match(replayUi, /role="status" aria-live="polite" aria-atomic="true"/);
  assert.match(replayUi, /aria-label=\{t\("replay\.markerJump", \{ label: marker\.label \}\)\}/);
  assert.match(replayUi, /setSrNotice\(t\("replay\.markerJumped"/);
  assert.match(replayUi, /aria-controls="replay-range-pop"/);
  assert.match(replayUi, /aria-labelledby="replay-range-title"/);
  assert.match(replayUi, /aria-describedby="replay-range-hint"/);
  assert.match(replayUi, /event\.key !== "Tab"/);
  assert.match(replayUi, /event\.shiftKey && document\.activeElement === first/);
  assert.match(replayUi, /aria-describedby="replay-timeline-hint"/);
  assert.match(replayUi, /aria-live="polite" aria-atomic="true"/);
  assert.match(replayCss, /input\[type="range"\]:focus-visible::-webkit-slider-thumb/);
  assert.match(replayCss, /input\[type="range"\]:focus-visible::-moz-range-thumb/);
  // Global reduced-motion rules in base.css/tokens.css cover replay transitions;
  // the replay screen must not add looping animations of its own.
  assert.doesNotMatch(replayCss, /animation:\s*[^;]*infinite/);
  assert.match(mock, /pinion\.mock\.replay-stress/);
  assert.match(mock, /private replayLibrary\(/);
});

test("Replay ko/en dictionaries keep key, placeholder and copy parity", () => {
  const koReplay = flatten((ko as Dict).replay, "replay");
  const enReplay = flatten((en as Dict).replay, "replay");
  const koKeys = Object.keys(koReplay).sort();
  const enKeys = Object.keys(enReplay).sort();
  assert.deepEqual(koKeys, enKeys, "ko/en replay dictionaries drifted");
  assert.ok(koKeys.length >= 80, `replay dictionary is unexpectedly small (${koKeys.length})`);
  for (const key of koKeys) {
    assert.ok(koReplay[key].trim().length > 0, `${key} is empty in ko`);
    assert.ok(enReplay[key].trim().length > 0, `${key} is empty in en`);
    assert.deepEqual(
      placeholders(koReplay[key]),
      placeholders(enReplay[key]),
      `${key} placeholders differ between ko and en`,
    );
  }
  assert.match(koReplay["replay.markerJumped"], /장면으로 옮겼어요\.$/);
  assert.match(enReplay["replay.markerJumped"], /^Moved to \{label\}\.$/);
  const koBlock = JSON.stringify((ko as Dict).replay);
  const enBlock = JSON.stringify((en as Dict).replay);
  assert.doesNotMatch(enBlock, /[가-힣]/, "English replay copy contains Korean");
  assert.doesNotMatch(
    `${koBlock}\n${enBlock}`,
    /\.mcpr|\.tmcpr|\bJSON\b|keyframe|quaternion|timeline|키프레임|쿼터니언|타임라인|브리지|\bIPC\b/i,
    "replay copy exposes an implementation term",
  );
});

test("R5 closes the docs, separate approval path and evidence pointers", () => {
  assert.ok(existsSync(new URL("../../docs/REPLAY_R5_APPROVAL.md", import.meta.url)));
  assert.ok(existsSync(new URL("../../docs/REPLAY_RELEASE_NOTES.md", import.meta.url)));
  for (const needle of [
    "release/client-1231-rc",
    "R5_GATE.md",
    "SHA256SUMS",
    "Windows",
    "macOS",
    "실기",
    "롤백",
    "승인",
  ]) {
    assert.ok(approval.includes(needle), `approval doc is missing ${needle}`);
  }
  for (const needle of ["초안", "미배포", "R5", "12/31", "REPLAY_R5_APPROVAL.md"]) {
    assert.ok(releaseNotes.includes(needle), `release notes draft is missing ${needle}`);
  }
  assert.match(status, /R5[^\n]*구현·검증 완료/);
  assert.ok(status.includes("/mnt/ssd240/evidence/fullmoon-replay/r5/"));
  assert.ok(status.includes("recovery-scenarios.json"));
  assert.ok(status.includes("compatibility-matrix.json"));
  assert.ok(status.includes("performance.json"));
  assert.ok(design.includes("R5 — 완성도·성능·배포 검증 (완료)"));
  assert.ok(design.includes("invalidate_summary_cache"));
  assert.ok(design.includes("REPLAY_R5_APPROVAL.md"));
});

test("npm test runs the R5 contract", () => {
  assert.ok(
    packageJson.scripts.test.includes("scripts/replaymod-r5-contract.test.ts"),
    "npm test does not run scripts/replaymod-r5-contract.test.ts",
  );
});
