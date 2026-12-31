/* R1 ReplayMod / Clip Studio contract.
 *
 * The native core is exercised by `cargo test --offline -j 2 replaymod`; this
 * test keeps the hand-maintained IPC surface, mock, Tauri commands, Studio
 * handoff and the R1–R4 design documents from drifting apart.
 */
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const bindings = source("src/core/bindings.ts");
const mock = source("src/core/mockCore.ts");
const tauri = source("src/core/tauriCore.ts");
const mainRs = source("src-tauri/src/main.rs");
const replayRs = source("src-tauri/src/replaymod.rs");
const design = source("../docs/REPLAYMOD_STUDIO.md");
const status = source("../REPLAY_STATUS.md");
const packageJson = JSON.parse(source("package.json")) as { scripts: Record<string, string> };
const fixture = new URL("../src-tauri/tests/fixtures/replaymod-valid.mcpr", import.meta.url);

const REPLAY_COMMANDS = [
  "replaymod_list",
  "replaymod_inspect",
  "replaymod_thumbnail",
  "replaymod_apply_preset",
  "replaymod_inject_highlights",
  "replaymod_send_to_studio",
  "replaymod_restore_camera",
  "replaymod_reveal",
  "replaymod_bridge_status",
  "replaymod_bridge_apply",
] as const;

test("all ten ReplayMod commands are declared, mocked, bridged and registered", () => {
  const bindingsSection = bindings.slice(
    bindings.indexOf("// replaymod"),
    bindings.indexOf("// studio —"),
  );
  assert.ok(bindingsSection.length > 0, "replaymod section missing from bindings.ts");

  for (const name of REPLAY_COMMANDS) {
    assert.match(
      bindingsSection,
      new RegExp(`\\b${name}\\([^)]*\\): Promise<[^;]+;`),
      `${name} missing from PinionCore`,
    );
    assert.match(mock, new RegExp(`async ${name}\\(`), `${name} missing from MockCore`);
    assert.ok(tauri.includes(`"${name}"`), `${name} missing from TauriCore invoke`);
    assert.match(mainRs, new RegExp(`replaymod::${name}`), `${name} not registered in main.rs`);
    assert.match(
      replayRs,
      new RegExp(`pub async fn ${name}\\(`),
      `${name} is not implemented as a Tauri command`,
    );
  }

  const declared = bindingsSection
    .split("\n")
    .filter((line) => /^\s*replaymod_[a-z_]+\(/.test(line));
  assert.equal(declared.length, REPLAY_COMMANDS.length, "PinionCore replaymod surface drifted");
});

test("ReplayMod types keep one-click presets and Studio handoff explicit", () => {
  assert.match(
    bindings,
    /export type ReplayCameraPreset = "orbit" \| "follow" \| "cinematic-pan" \| "dramatic-zoom";/,
  );
  assert.match(bindings, /export interface ReplayStudioHandoff \{/);
  assert.match(bindings, /mediaBin: StudioMediaImportResult;/);
  assert.match(bindings, /markers: StudioMarker\[\];/);
  assert.match(bindings, /ReplayHighlightRequest/);
  assert.match(bindings, /clipOffsetMs\?: number;/);
  assert.match(bindings, /focus\?: \[number, number, number\] \| null;/);
  assert.match(bindings, /hasBackup: boolean;/);
  assert.match(bindings, /replaymod_restore_camera\(id: string\)/);
  assert.match(bindings, /replaymod_reveal\(id\?: string \| null\)/);
  assert.match(bindings, /export interface ReplayBridgeSnapshot \{/);
  assert.match(bindings, /export interface ReplayBridgeEvent \{/);
  assert.match(bindings, /replaymod_bridge_status\(\): Promise<ReplayBridgeSnapshot>/);
  assert.match(bindings, /replaymod_bridge_apply\(id: string\): Promise<ReplayBridgeApplyResult>/);
  assert.match(bindings, /StudioMarker,/);
});

test("Rust core implements safe parsing, lossless rewriting and all four presets", () => {
  for (const required of [
    "replay_recordings",
    "replay_videos",
    "metaData.json",
    "markers.json",
    "timelines.json",
    "thumb.jpg",
    "recording.tmcpr",
    "raw_copy_file",
    "replace_prepared",
    "MAX_ARCHIVE_ENTRIES",
    "MAX_COMPRESSION_RATIO",
    "MAX_MARKERS_BYTES",
    "safe_entry_name",
    "ReplayCameraPreset::Orbit",
    "ReplayCameraPreset::Follow",
    "ReplayCameraPreset::CinematicPan",
    "ReplayCameraPreset::DramaticZoom",
    "studio::import_media_in",
    "ReplayStudioHandoff",
    "StudioMarker",
    "restore_camera_in",
    "has_backup",
    "reveal_in",
    "replay_reveal_command",
  ]) {
    assert.ok(replayRs.includes(required), `replaymod.rs is missing ${required}`);
  }
  assert.match(replayRs, /"\.\.\"/);
  assert.match(replayRs, /\.bak/);
  assert.match(replayRs, /recording_fingerprint/);
  assert.match(replayRs, /create_new\(true\)/);
  assert.match(replayRs, /take\(limit\.saturating_add\(1\)\)/);
});

test("mock core mirrors presets, marker injection and media-bin handoff", () => {
  for (const preset of ["orbit", "follow", "cinematic-pan", "dramatic-zoom"]) {
    const escaped = preset.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    assert.match(
      mock,
      new RegExp(`(?:^|[\\s{])["\']?${escaped}["\']?\\s*:`),
      `MockCore missing preset ${preset}`,
    );
  }
  assert.match(mock, /async replaymod_apply_preset/);
  assert.match(mock, /async replaymod_inject_highlights/);
  assert.match(mock, /async replaymod_restore_camera/);
  assert.match(mock, /async replaymod_reveal/);
  assert.match(mock, /hasBackup/);
  assert.match(mock, /mediaBin,/);
  assert.match(mock, /[`"]Fullmoon · \$\{kind\}[`"]/);
  assert.match(mock, /StudioMarker\[\]/);
});

test("R1–R4 design and status documents carry the PUBG-replay-style UX", () => {
  for (const milestone of ["R1", "R2", "R3", "R4"]) {
    assert.ok(design.includes(milestone), `design missing ${milestone}`);
    assert.ok(status.includes(milestone), `status missing ${milestone}`);
  }
  for (const label of ["3인칭 궤도", "팔로우", "시네마틱 팬", "슬로우 줌", "Fullmoon Clip Studio로 보내기"]) {
    assert.ok(design.includes(label), `design missing UX label ${label}`);
  }
  assert.match(design, /\.tmcpr/);
  assert.match(design, /기술 용어/);
  assert.match(design, /replay_recordings\/\*\.mcpr/);
  assert.match(design, /replay_videos\/\*\.mp4/);
  assert.match(design, /원자적 교체/);
  assert.match(design, /12\/31 릴리즈/);
  assert.match(status, /구현·검증 완료/);
  assert.match(status, /replaymod_send_to_studio/);
});

test("R2 exposes the Replay browser from Clips and Studio with jargon-free one-click controls", () => {
  const replayUi = source("src/screens/Replay.tsx");
  const app = source("src/App.tsx");
  const store = source("src/state/store.tsx");
  const sidebar = source("src/components/Sidebar.tsx");
  const palette = source("src/components/CommandPalette.tsx");
  const clips = source("src/screens/Clips.tsx");
  const studio = source("src/screens/ClipStudio.tsx");
  const studioModel = source("src/studio/model.ts");
  const koText = source("src/i18n/ko.ts");
  const enText = source("src/i18n/en.ts");

  assert.match(replayUi, /export function ReplayScreen/);
  for (const method of [
    "replaymod_list",
    "replaymod_inspect",
    "replaymod_apply_preset",
    "replaymod_restore_camera",
    "replaymod_send_to_studio",
  ]) {
    assert.ok(replayUi.includes(`${method}(`), `Replay UI does not call ${method}`);
  }
  for (const preset of ["orbit", "follow", "cinematic-pan", "dramatic-zoom"]) {
    assert.ok(replayUi.includes(`id: "${preset}"`), `Replay UI misses preset ${preset}`);
  }
  assert.match(replayUi, /data-replay-marker=/);
  assert.match(replayUi, /data-replay-jump=/);
  assert.match(replayUi, /data-replay-preset=/);
  assert.match(replayUi, /data-replay-restore/);
  assert.match(replayUi, /data-replay-send/);
  assert.match(replayUi, /data-replay-range-open/);
  assert.match(replayUi, /data-replay-range-set/);
  assert.match(replayUi, /startMs: rangeStartMs/);
  assert.match(replayUi, /endMs: rangeEndMs/);
  assert.match(replayUi, /<ClipStudio[\s\S]*replayHandoff=/);
  for (const state of ["replay-state-panel", "inspectionError", "!viewItem.readable", "friendlyError"]) {
    assert.ok(replayUi.includes(state), `Replay UI misses state branch ${state}`);
  }

  assert.match(app, /replay: ReplayScreen/);
  assert.match(store, /"clips" \| "replay"/);
  assert.match(sidebar, /"clips", "replay"/);
  assert.match(palette, /\{ id: "replay", icon: "replay" \}/);
  assert.match(clips, /data-clips-open-replay/);
  assert.match(studio, /data-studio-replay-open/);
  assert.match(studio, /replay\.camFirstPerson/);
  assert.match(studio, /replay\.camThirdPerson/);
  assert.match(studioModel, /firstPerson/);
  assert.match(studioModel, /thirdPerson/);

  for (const [name, text] of [["ko", koText], ["en", enText]] as const) {
    const start = text.indexOf("  replay: {");
    const end = text.indexOf("  studio: {", start);
    assert.ok(start >= 0 && end > start, `${name} replay dictionary missing`);
    const block = text.slice(start, end);
    assert.doesNotMatch(
      block,
      /\.mcpr|\.tmcpr|json|keyframe|quaternion|timeline|키프레임|쿼터니언|타임라인/i,
      `${name} replay copy exposes a technical term`,
    );
    for (const label of ["3인칭 궤도", "팔로우", "시네마틱 팬", "슬로우 줌", "Fullmoon Clip Studio로 보내기"]) {
      if (name === "ko") assert.ok(block.includes(label), `ko replay copy misses ${label}`);
    }
    for (const state of [
      "loadError",
      "emptyTitle",
      "unreadable",
      "readOnly",
      "restore",
      "finishedVideoNote",
      "videoBarHint",
      "rangeTitle",
      "rangeSet",
      "appliedRange",
      "camFirstPerson",
      "camThirdPerson",
    ]) {
      assert.match(block, new RegExp(`\\b${state}:`), `${name} replay copy misses ${state}`);
    }
  }
});

test("the committed .mcpr fixture is a real ZIP and the test command is wired", () => {
  assert.ok(existsSync(fixture), "replaymod fixture missing");
  const bytes = readFileSync(fixture);
  assert.deepEqual([...bytes.subarray(0, 4)], [0x50, 0x4b, 0x03, 0x04], "fixture is not a ZIP");
  assert.ok(bytes.length > 500 && bytes.length < 100_000, "fixture should stay small");
  assert.ok(
    packageJson.scripts.test.includes("scripts/replaymod-contract.test.ts"),
    "npm test does not run the ReplayMod contract",
  );
});
