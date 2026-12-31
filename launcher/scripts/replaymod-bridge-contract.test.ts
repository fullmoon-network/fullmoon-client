/* R3 optional in-game ReplayMod bridge contract.
 *
 * The Fabric mod (pinion-mod) emits `pinion/replaymod-bridge/{state.json,events.jsonl}`
 * only when Fabric reports ReplayMod as installed. This test keeps the Java
 * protocol, the Rust reader (`replaymod.rs`), the TS surface and the shared
 * fixture from drifting, and pins the "ReplayMod absent = zero footprint"
 * rules in source so they cannot silently regress.
 */
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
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

const modRoot = new URL("../../pinion-mod/", import.meta.url);
const javaDir = new URL("src/main/java/dev/pinion/bridge/replay/", modRoot);
const javaTestDir = new URL("src/test/java/dev/pinion/bridge/replay/", modRoot);
const javaFiles = readdirSync(javaDir).filter((name) => name.endsWith(".java"));

const protocol = readFileSync(new URL("ReplayBridgeProtocol.java", javaDir), "utf8");
const probe = readFileSync(new URL("ReplayBridgeProbe.java", javaDir), "utf8");
const core = readFileSync(new URL("ReplayBridgeCore.java", javaDir), "utf8");
const bootstrap = readFileSync(new URL("ReplayBridgeBootstrap.java", javaDir), "utf8");
const fabricJson = JSON.parse(source("../pinion-mod/src/main/resources/fabric.mod.json")) as {
  depends: Record<string, string>;
  suggests?: Record<string, string>;
};

const eventsFixture = source("src-tauri/tests/fixtures/replaymod-bridge-events.jsonl")
  .split(/\r?\n/)
  .map((line) => line.trim())
  .filter(Boolean)
  .map((line) => JSON.parse(line) as Record<string, unknown>);
const stateFixture = JSON.parse(
  source("src-tauri/tests/fixtures/replaymod-bridge-state.json"),
) as Record<string, unknown>;

test("Java, Rust and TS agree on protocol 1, files and event types", () => {
  for (const required of [
    "public static final int PROTOCOL = 1;",
    "BRIDGE_DIR = \"replaymod-bridge\"",
    "STATE_FILE = \"state.json\"",
    "EVENTS_FILE = \"events.jsonl\"",
    "TYPE_BRIDGE_READY = \"bridge_ready\"",
    "TYPE_HIGHLIGHT = \"highlight\"",
    "TYPE_PRESET_REQUEST = \"preset_request\"",
    "\"orbit\", \"follow\", \"cinematic-pan\", \"dramatic-zoom\"",
    "MAX_LABEL_CHARS = 80",
    "MAX_EVENT_LINE_BYTES = 4096",
  ]) {
    assert.ok(protocol.includes(required), `ReplayBridgeProtocol.java misses ${required}`);
  }

  for (const required of [
    "const BRIDGE_PROTOCOL: u32 = 1;",
    "const BRIDGE_DIR: &str = \"pinion/replaymod-bridge\";",
    "const BRIDGE_STATE_FILE: &str = \"state.json\";",
    "const BRIDGE_EVENTS_FILE: &str = \"events.jsonl\";",
    "const BRIDGE_TYPE_BRIDGE_READY: &str = \"bridge_ready\";",
    "const BRIDGE_TYPE_HIGHLIGHT: &str = \"highlight\";",
    "const BRIDGE_TYPE_PRESET_REQUEST: &str = \"preset_request\";",
    "const MAX_BRIDGE_STATE_BYTES: u64 = 64 * 1024;",
    "const MAX_BRIDGE_EVENTS_BYTES: u64 = 4 * 1024 * 1024;",
    "const MAX_BRIDGE_EVENTS: usize = 2000;",
    "const MAX_BRIDGE_LINE_BYTES: usize = 4096;",
    "const MAX_BRIDGE_LABEL_CHARS: usize = 80;",
  ]) {
    assert.ok(replayRs.includes(required), `replaymod.rs misses ${required}`);
  }

  assert.match(
    bindings,
    /export type ReplayBridgeEventType = "bridge_ready" \| "highlight" \| "preset_request";/,
  );
  const bindingsSection = bindings.slice(
    bindings.indexOf("export interface ReplayBridgeEvent"),
    bindings.indexOf("// ── events"),
  );
  for (const field of [
    "protocol: number",
    "seq: number",
    "type: ReplayBridgeEventType",
    "atMs: number",
    "offsetMs?: number | null",
    "kind?: string | null",
    "label?: string | null",
    "preset?: ReplayCameraPreset | null",
    "startMs?: number | null",
    "endMs?: number | null",
    "replaymodVersion?: string | null",
  ]) {
    assert.ok(bindingsSection.includes(field), `ReplayBridgeEvent misses ${field}`);
  }
  assert.match(bindings, /export interface ReplayBridgeSnapshot \{/);
  assert.match(bindings, /markerApi: boolean;/);
  assert.match(bindings, /discarded: number;/);
  assert.match(bindings, /export interface ReplayBridgeApplyResult \{/);
  assert.match(bindings, /bridgeActive: boolean;/);
  assert.match(bindings, /highlightsRequested: number;/);
  assert.match(bindings, /highlightsAdded: number;/);
});

test("the shared bridge fixture is protocol 1 and matches every field the readers expect", () => {
  assert.equal(eventsFixture.length, 4);
  const allowed = new Set(["bridge_ready", "highlight", "preset_request"]);
  let previousSeq = 0;
  for (const event of eventsFixture) {
    assert.equal(event.protocol, 1);
    assert.equal(typeof event.seq, "number");
    assert.ok((event.seq as number) > previousSeq, "seq must increase");
    previousSeq = event.seq as number;
    assert.equal(typeof event.atMs, "number");
    assert.ok(allowed.has(event.type as string), `unexpected event type ${String(event.type)}`);
    if (event.type === "highlight") {
      assert.equal(typeof event.kind, "string");
      assert.equal(typeof event.label, "string");
      assert.equal(typeof event.offsetMs, "number");
    }
    if (event.type === "preset_request") {
      assert.ok(
        ["orbit", "follow", "cinematic-pan", "dramatic-zoom"].includes(event.preset as string),
        `unexpected preset ${String(event.preset)}`,
      );
    }
  }
  assert.deepEqual(
    eventsFixture.map((event) => event.type),
    ["bridge_ready", "highlight", "preset_request", "highlight"],
  );

  assert.equal(stateFixture.protocol, 1);
  assert.equal(stateFixture.active, true);
  assert.equal(typeof stateFixture.replaymodVersion, "string");
  assert.equal(typeof stateFixture.modVersion, "string");
  assert.equal(typeof stateFixture.markerApi, "boolean");
  assert.equal(typeof stateFixture.updatedAtMs, "number");
  assert.equal(stateFixture.lastSeq, eventsFixture.length);
});

test("ReplayMod stays optional: no compile dependency, isModLoaded gate first, no listener when absent", () => {
  assert.equal(fabricJson.depends.replaymod, undefined, "replaymod must not be a hard dependency");
  assert.ok(fabricJson.suggests?.replaymod, "fabric.mod.json should list replaymod as suggested");

  for (const name of javaFiles) {
    const text = readFileSync(new URL(name, javaDir), "utf8");
    assert.ok(!/import\s+com\.replaymod/.test(text), `${name} must not compile against ReplayMod`);
    if (name !== "ReplayBridgeProbe.java") {
      assert.ok(!text.includes("com.replaymod."), `${name} must not name ReplayMod classes outside the probe`);
    }
  }

  assert.match(probe, /Class\.forName\(name, false, effective\)/);
  assert.match(probe, /catch \(ClassNotFoundException \| LinkageError \| SecurityException absent\)/);
  assert.match(probe, /ENTRY_CLASS = "com\.replaymod\.replay\.ReplayModReplay"/);
  assert.match(probe, /MARKER_CLASS = "com\.replaymod\.replaystudio\.data\.Marker"/);

  const gate = bootstrap.indexOf("isModLoaded(REPLAYMOD_ID)");
  const construct = bootstrap.indexOf("new ReplayBridgeCore(");
  const keybind = bootstrap.indexOf("KeyMappingHelper.registerKeyMapping");
  const tick = bootstrap.indexOf("ClientTickEvents.END_CLIENT_TICK.register");
  assert.ok(gate >= 0 && construct > gate && keybind > construct && tick > construct,
    "the isModLoaded gate must run before any bridge construction or hook registration");
  assert.match(bootstrap, /if \(!FabricLoader\.getInstance\(\)\.isModLoaded\(REPLAYMOD_ID\)\) \{[\s\S]*?return;/);

  // Core-level gate: absent mod returns before the probe and before any file access.
  const absentGate = core.indexOf("if (!replayModLoaded.getAsBoolean())");
  const probeCall = core.indexOf("probeCalls++;");
  assert.ok(absentGate >= 0 && probeCall > absentGate, "probe must only run after the mod gate");
  assert.match(core, /if \(!replayModLoaded\.getAsBoolean\(\)\) \{[\s\S]*?return false;[\s\S]*?\}/);
  for (const record of ["recordHighlight", "requestPreset"]) {
    const start = core.indexOf(`public boolean ${record}`);
    assert.ok(start >= 0, `${record} missing`);
    assert.match(core.slice(start, start + 320), /if \(!active[^)]*\)+ \{\s*return false;\s*\}/,
      `${record} must be a boolean check while inactive`);
  }
  assert.ok(!core.includes("new Thread") && !core.includes("Executors."),
    "the bridge owns no threads or timers");
});

test("mod tests pin the ReplayMod-absent no-op, probe failures and the source rules", () => {
  const coreTest = readFileSync(new URL("ReplayBridgeCoreTest.java", javaTestDir), "utf8");
  const protocolTest = readFileSync(new URL("ReplayBridgeProtocolTest.java", javaTestDir), "utf8");
  const fixtureTest = readFileSync(new URL("ReplayBridgeFixtureContractTest.java", javaTestDir), "utf8");
  for (const name of [
    "missingReplayModIsAZeroFootprintNoOp",
    "probeFailureDegradesToInactiveWithoutThrowing",
    "realReflectiveProbeReportsAbsentReplayModWithoutClassNotFound",
    "readonlyGameDirectoryDegradesToInactiveInsteadOfCrashing",
    "seqResumesAcrossSessionsAndJoinsResetTheOffset",
  ]) {
    assert.ok(coreTest.includes(name), `ReplayBridgeCoreTest misses ${name}`);
  }
  assert.ok(coreTest.includes("NoClassDefFoundError"));
  assert.ok(coreTest.includes("assertFalse(Files.exists(bridge.directory()))"));
  assert.ok(protocolTest.includes("parseEventLineSkipsBlankMalformedAndForeignProtocols"));
  assert.ok(fixtureTest.includes("noSourceFileImportsReplayModAndOnlyTheProbeNamesItsClasses"));
  assert.ok(fixtureTest.includes("fabricMetadataKeepsReplayModOptional"));
});

test("Rust reader bounds the spool and wire-injects highlights plus the latest preset", () => {
  for (const required of [
    "pub struct ReplayBridgeEvent {",
    "pub struct ReplayBridgeSnapshot {",
    "pub struct ReplayBridgeApplyResult {",
    "fn bridge_bases(",
    "fn read_bridge_file(",
    "fn read_bridge_tail(",
    "fn parse_bridge_events(",
    "fn bridge_snapshot_sync(",
    "pub async fn bridge_snapshot_in(",
    "fn bridge_event_offset_ms(",
    "fn bridge_preset_range(",
    "fn bridge_plan(",
    "fn parse_preset_name(",
    "pub async fn apply_bridge_in(",
    "symlink_metadata",
    "SeekFrom::Start",
    "take(limit",
    "MAX_BRIDGE_EVENTS",
    "sanitize_kind",
    "inject_highlights_in",
    "apply_preset_in",
  ]) {
    assert.ok(replayRs.includes(required), `replaymod.rs misses ${required}`);
  }
  for (const testName of [
    "bridge_snapshot_reads_the_shared_protocol_one_fixture",
    "bridge_snapshot_finds_instance_minecraft_directories",
    "bridge_snapshot_skips_malformed_foreign_and_oversized_lines",
    "bridge_tail_parser_drops_the_partial_first_line",
    "bridge_preset_range_falls_back_to_the_whole_replay_when_invalid",
    "missing_bridge_is_inactive_and_apply_leaves_the_recording_untouched",
    "apply_bridge_injects_windowed_highlights_and_the_latest_preset_losslessly",
    "bridge_events_outside_the_recording_window_are_ignored",
  ]) {
    assert.ok(replayRs.includes(testName), `replaymod.rs misses test ${testName}`);
  }
  assert.ok(mainRs.includes("replaymod::replaymod_bridge_status"));
  assert.ok(mainRs.includes("replaymod::replaymod_bridge_apply"));
  assert.ok(existsSync(new URL("../src-tauri/tests/fixtures/replaymod-bridge-events.jsonl", import.meta.url)));
});

test("TS surface, mock and Tauri bridge mirror the protocol", () => {
  assert.ok(tauri.includes(`"replaymod_bridge_status"`));
  assert.ok(tauri.includes(`"replaymod_bridge_apply"`));
  assert.ok(mock.includes("async replaymod_bridge_status("));
  assert.ok(mock.includes("async replaymod_bridge_apply("));
  assert.ok(mock.includes(`type: "bridge_ready"`));
  assert.ok(mock.includes(`type: "highlight"`));
  assert.ok(mock.includes(`type: "preset_request"`));
  assert.ok(mock.includes("bridgeActive"));
  assert.ok(mock.includes("highlightsRequested"));
  assert.ok(mock.includes("highlightsAdded"));
  assert.ok(!/import\s+.*replaymod/i.test(mock), "mock must not import native modules");
});

test("R3 design and status documents describe the optional bridge", () => {
  assert.ok(design.includes("R3"));
  assert.ok(design.includes("replaymod-bridge"));
  assert.ok(design.includes("events.jsonl"));
  assert.ok(design.includes("state.json"));
  assert.ok(design.includes("isModLoaded"));
  assert.ok(design.includes("ClassNotFoundException"));
  assert.ok(status.includes("R3"));
  assert.ok(status.includes("replaymod-bridge"));
  assert.ok(status.includes("구현·검증 완료"));
  assert.ok(status.includes("replaymod_bridge_status"));
  assert.ok(status.includes("replaymod_bridge_apply"));
});
test("R4 Replay UI loads in-game highlights only when there are marks to bring in", () => {
  const replayUi = source("src/screens/Replay.tsx");
  assert.match(replayUi, /\.replaymod_bridge_status\(\)/);
  assert.match(replayUi, /core\.replaymod_bridge_apply\(viewItem\.id\)/);
  assert.match(replayUi, /event\.type === "highlight"/);
  assert.match(replayUi, /bridgeHighlights > 0/);
  assert.match(replayUi, /data-replay-bridge-load/);
  assert.match(replayUi, /setCameraNotice\(\{\s*tone: "success"/);

  for (const [name, path] of [
    ["ko", "src/i18n/ko.ts"],
    ["en", "src/i18n/en.ts"],
  ] as const) {
    const text = source(path);
    const start = text.indexOf("  replay: {");
    const end = text.indexOf("  studio: {", start);
    const block = text.slice(start, end);
    assert.doesNotMatch(
      block,
      /브리지|이벤트|\bIPC\b|\bJSON\b|키프레임|쿼터니언|타임라인/i,
      `${name} replay copy exposes an implementation term`,
    );
    assert.match(block, /bridgeApply:/, `${name} replay copy misses the one-click label`);
  }
});
