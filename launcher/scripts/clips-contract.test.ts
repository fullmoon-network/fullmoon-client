/* The UI half of the clip feature, checked against the frozen core contract.
 *
 * The Rust core lives in another worktree, so this test reads the hand-maintained
 * bindings instead: every command the screen calls must be declared there and
 * implemented by MockCore, and both dictionaries must carry the same copy. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import en from "../src/i18n/en.ts";
import ko from "../src/i18n/ko.ts";
import {
  clipCommandError,
  clipEventPayload,
  clipPublishError,
  clipSettingsView,
} from "../src/core/clipView.ts";
import {
  clipConnectionErrorLabel,
  clipGameLabel,
  clipJobStatusKey,
  clipKindLabel,
  clipObsLabel,
} from "../src/screens/clipLabels.ts";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const bindings = source("src/core/bindings.ts");
const mock = source("src/core/mockCore.ts");
const screen = source("src/screens/Clips.tsx");
const social = source("src/screens/ClipSocial.tsx");
const editor = source("src/screens/ClipEditor.tsx");
const sidebar = source("src/components/Sidebar.tsx");
const palette = source("src/components/CommandPalette.tsx");
const app = source("src/App.tsx");
const store = source("src/state/store.tsx");
const tauri = source("src/core/tauriCore.ts");
const video = source("src/core/video.ts");

const CLIP_METHODS = [
  "clips_pin",
  "clips_storage_stats",
  "clips_cleanup",
  "clips_extract_event_clips",
  "clips_upload_holds",
  "clips_list",
  "clips_status",
  "clips_save",
  "clips_replay_start",
  "clips_replay_stop",
  "clips_delete",
  "clips_reveal",
  "clips_open",
  "clips_settings_get",
  "clips_settings_set",
  "clips_thumbnail",
] as const;

function flatten(
  value: unknown,
  prefix = "",
  out: Record<string, string> = {},
): Record<string, string> {
  if (typeof value === "string") {
    out[prefix] = value;
    return out;
  }
  if (value !== null && typeof value === "object") {
    for (const [key, child] of Object.entries(value)) {
      flatten(child, prefix ? `${prefix}.${key}` : key, out);
    }
  }
  return out;
}

test("all ten clip commands are non-optional on the frozen contract", () => {
  const section = bindings.slice(
    bindings.indexOf("// clips —"),
    bindings.indexOf("// event subscription"),
  );
  assert.ok(section.length > 0, "the clips section of bindings.ts is missing");
  for (const method of CLIP_METHODS) {
    const declared = section.match(
      new RegExp(`^\\s*${method}\\([^)]*\\): Promise<[^;]+;`, "m"),
    );
    assert.ok(declared, `${method} is not declared as a method on PinionCore`);
    assert.doesNotMatch(declared![0], /\?/, `${method} must not be optional`);
  }
});

test("MockCore implements all ten clip commands", () => {
  assert.match(mock, /class MockCore implements PinionCore/);
  const section = mock.slice(mock.indexOf("/* ── clips:"));
  assert.ok(section.length > 0, "the clips section of MockCore is missing");
  for (const method of CLIP_METHODS) {
    assert.match(
      section,
      new RegExp(`async ${method}\\(`),
      `${method} is missing from MockCore`,
    );
  }
});

test("the clips screen is wired into navigation and the store", () => {
  assert.match(screen, /export function ClipsScreen/);
  assert.match(screen, /core\.clips_save\(\)/);
  assert.match(screen, /clips:\/\/saved/);
  assert.match(screen, /clips:\/\/error/);
  assert.match(sidebar, /items: \["cosmetics", "clips", "replay", "accounts"\]/);
  assert.match(sidebar, /clips: \(\n\s+<>\n\s+<rect/);
  assert.match(palette, /\{ id: "clips", icon: "clips" \}/);
  assert.match(app, /clips: ClipsScreen/);
  assert.match(store, /"mods" \| "clips"/);
  assert.match(store, /core\.on\("clips:\/\/saved"/);
  assert.match(store, /core\.on\("clips:\/\/error"/);
});

test("the Korean clip copy is polite 해요체, never 합쇼체 or 반말", () => {
  const leaves = flatten(ko.clips, "clips");
  assert.ok(
    Object.keys(leaves).length >= 35,
    "the clips dictionary is unexpectedly small",
  );
  for (const [path, text] of Object.entries(leaves)) {
    assert.doesNotMatch(
      text,
      /(습니다|합니다|입니다|해라|한다|했다)\.?$/,
      `clips.${path}`,
    );
  }
  for (const key of [
    "subtitle",
    "enabledHint",
    "setupHelp",
    "passwordNote",
    "settingsSaved",
    "savedToast",
    "deletedToast",
    "emptyHint",
  ]) {
    assert.match(
      leaves[`clips.${key}`] ?? "",
      /(요\.|세요\.)$/,
      `clips.${key} needs a 해요체 ending`,
    );
  }
  assert.equal(leaves["clips.saveNow"], "지금 클립 저장");
  assert.equal(leaves["clips.emptyTitle"], "아직 클립이 없어요");
  assert.equal(leaves["clips.savedToast"], "클립을 저장했어요.");
  for (const copy of [ko.clips, en.clips])
    assert.doesNotMatch(
      Object.values(flatten(copy)).join(" "),
      /OBS|WebSocket|ffmpeg|password|비밀번호|패스워드|포트|ws:\/\/|127\.0\.0\.1|:4455|:4466/i,
    );
});

test("the English clip copy contains no Korean and no backend jargon", () => {
  const leaves = Object.values(flatten(en.clips));
  assert.ok(leaves.length >= 35);
  for (const text of leaves) {
    assert.doesNotMatch(text, /[\uac00-\ud7a3]/, `English copy leaked Korean: ${text}`);
    assert.doesNotMatch(
      text,
      /\bOBS\b|WebSocket|ffmpeg|127\.0\.0\.1|:4455|:4466|ws:\/\/|\bport\b|\bpassword\b|\bobs\b/i,
    );
  }
  const editor = source("src/screens/ClipEditor.tsx");
  assert.doesNotMatch(editor, />H\.264|>HEVC<|>AV1</, "codec labels come from the dictionaries");
  assert.match(editor, /clips\.codecs\.h264/);
  assert.match(editor, /clips\.codecs\.hevc/);
  assert.match(editor, /clips\.codecs\.av1/);
});

test("clip failures never print raw core errors to the player", () => {
  for (const [name, text] of [
    ["Clips.tsx", screen],
    ["ClipEditor.tsx", editor],
    ["ClipSocial.tsx", social],
  ] as const) {
    assert.doesNotMatch(text, /errText\(/, `${name} must not print raw core errors`);
  }
  const clipErrorHandler = store.slice(
    store.indexOf("const offClipError"),
    store.indexOf("return () => {", store.indexOf("const offClipError")),
  );
  assert.ok(clipErrorHandler.length > 0, "the store clip error listener is missing");
  assert.doesNotMatch(clipErrorHandler, /errText\(/);
  assert.match(clipErrorHandler, /toast\("error", t\("clips\.failed"\)\)/);
  for (const key of ["loadError", "settingsError", "openError", "revealError", "deleteError"]) {
    assert.match(screen, new RegExp(`clips\\.${key}`), `Clips.tsx uses clips.${key}`);
    assert.ok(ko.clips[key as keyof typeof ko.clips], `ko has clips.${key}`);
  }
  assert.match(source("src/screens/ClipEditor.tsx"), /BRAND\.name/, "the 300 MB target uses the brand name");
});

test("the clip webview contract carries no OBS wiring or raw core errors", () => {
  const settingsBlock = bindings.match(/export interface ClipSettings \{([^}]*)\}/)?.[1] ?? "";
  assert.ok(settingsBlock, "ClipSettings is missing");
  assert.doesNotMatch(settingsBlock, /obs|password|ffmpeg|port|path/i);
  for (const field of ["enabled", "automatic", "hotkey"]) {
    assert.match(settingsBlock, new RegExp(`\\b${field}\\b`));
  }
  assert.match(bindings, /clips_settings_get\(\): Promise<ClipSettings>/);
  assert.doesNotMatch(bindings, /clips_settings_(get|set)\([^)]*\): Promise<CoreClipSettings>/);
  assert.match(bindings, /"clips:\/\/error":\s*\{\s*message:\s*"failed"\s*\}/);

  assert.match(tauri, /clipSettingsView\(await this\.clipCall<CoreClipSettings>\("clips_settings_get"\)\)/);
  assert.match(tauri, /clipSettingsView\(await this\.clipCall<CoreClipSettings>\("clips_settings_set"/);
  assert.match(tauri, /clipEventPayload\(event, e\.payload\)/);
  assert.match(tauri, /clipCommandError\(e\)/, "clip command rejections must be normalized");
  assert.match(video, /clipCommandError\(e\)/, "desktop preview/export errors must be normalized");
  assert.match(video, /clipPublishError\(e\)/, "publish errors must be normalized before the queue");

  const view = clipSettingsView({
    enabled: false,
    automatic: true,
    hotkey: "Ctrl+F9",
    obsUrl: "ws://127.0.0.1:4455",
    obsPassword: "unit-secret",
    ffmpegPath: "/usr/bin/ffmpeg",
  });
  assert.deepEqual(view, { enabled: false, automatic: true, hotkey: "Ctrl+F9", maxStorageGb: 10, retentionDays: 30, autoTrimEvents: true });
  assert.deepEqual(Object.keys(view).sort(), ["autoTrimEvents", "automatic", "enabled", "hotkey", "maxStorageGb", "retentionDays"]);

  assert.deepEqual(
    clipEventPayload("clips://error", {
      message: "OBS rejected the password at ws://127.0.0.1:4455",
    }),
    { message: "failed" },
  );
  assert.deepEqual(
    clipEventPayload("clips://saved", { id: "clip" }),
    { id: "clip" },
  );
  assert.deepEqual(
    clipEventPayload("clips://pubg-event", { kind: "kill", confidence: 0.9 }),
    { kind: "kill", confidence: 0.9 },
  );
  assert.equal(
    clipCommandError("OBS rejected the password at ws://127.0.0.1:4455"),
    "failed",
  );
  assert.equal(clipCommandError("hotkey"), "hotkey");
  assert.equal(clipCommandError("busy"), "busy");
  assert.equal(
    clipPublishError("ffmpeg exited with code 3: OBS refused"),
    "network",
  );
  assert.equal(clipPublishError("token"), "token");
  assert.equal(clipPublishError("rate:90"), "rate:90");
  assert.equal(clipPublishError("cancelled"), "cancelled");

  const rustCommands = source("src-tauri/src/commands.rs");
  const rustClips = source("src-tauri/src/clips.rs");
  const rustError = source("src-tauri/src/error.rs");
  const rustSocial = source("src-tauri/src/social.rs");
  assert.match(rustCommands, /pub async fn clips_settings_get\(\) -> Result<ClipSettingsView>/);
  assert.match(rustCommands, /pub async fn clips_settings_set\([\s\S]*?\) -> Result<ClipSettingsView>/);
  assert.match(rustCommands, /clip_ui_error/);
  assert.match(rustError, /pub fn clip_ui_error/);
  assert.doesNotMatch(
    rustClips,
    /message:\s*e\.to_string\(\)/,
    "clips://error must not forward the core's raw OBS/transport text",
  );
  assert.match(rustClips, /message:\s*"failed"\.into\(\)/);
  assert.match(rustSocial, /publish_ui_error/);

  const uiCopy = [screen, editor, social, store].join("\n");
  assert.doesNotMatch(uiCopy, /obsUrl|obsPassword|ffmpegPath|WebSocket|ffmpeg|ws:\/\/|127\.0\.0\.1|:4455|:4466/i);
  assert.doesNotMatch(uiCopy, /\bOBS\b/);
  assert.doesNotMatch(uiCopy, /t\(`clips\./, "clip labels must go through the whitelist helpers");
});

test("unknown clip values fall back to localized copy instead of raw keys", () => {
  const tKo = (path: string) => flatten(ko)[path] ?? path;
  assert.equal(clipObsLabel(tKo, "connecting"), ko.clips.obs.disconnected);
  assert.equal(clipObsLabel(tKo, "error"), ko.clips.obs.error);
  assert.equal(clipKindLabel(tKo, "airdrop"), ko.clips.kinds.highlight);
  assert.equal(clipKindLabel(tKo, "kill"), ko.clips.kinds.kill);
  assert.equal(clipGameLabel(tKo, "valorant"), ko.clips.games.other);
  assert.equal(clipGameLabel(tKo, "pubg"), ko.clips.games.pubg);
  assert.equal(clipConnectionErrorLabel(tKo, "raw"), ko.clips.linkError);
  assert.equal(clipConnectionErrorLabel(tKo, "badToken"), ko.clips.badToken);
  assert.equal(
    tKo(
      clipJobStatusKey(
        {
          state: "failed",
          percent: 0,
          error: "OBS rejected the password at ws://127.0.0.1:4455",
        },
        "idle",
      ),
    ),
    ko.clips.failed,
  );
  assert.equal(
    clipJobStatusKey({ state: "failed", percent: 0, error: "rate" }, "idle", true),
    "clips.rateWait",
  );
  assert.equal(
    clipJobStatusKey({ state: "failed", percent: 0, error: "rate" }, "idle", false),
    "clips.rateReady",
  );
  assert.equal(
    clipJobStatusKey({ state: "failed", percent: 0, error: "limit" }, "idle"),
    "clips.tooLarge",
  );
  for (const label of [
    clipKindLabel(tKo, "airdrop"),
    clipObsLabel(tKo, "connecting"),
    clipGameLabel(tKo, "valorant"),
  ]) {
    assert.ok(!label.includes("clips."), `fallback leaked an i18n path: ${label}`);
    assert.ok(label.length > 0, "fallback copy is empty");
  }
});

test("neither dictionary misses a leaf key", () => {
  const koKeys = Object.keys(flatten(ko)).sort();
  const enKeys = Object.keys(flatten(en)).sort();
  assert.deepEqual(koKeys, enKeys);
  assert.ok(koKeys.includes("nav.clips"));
  assert.ok(koKeys.includes("topbar.sub.clips"));
  assert.ok(koKeys.includes("clips.setupTitle"));
});

import {
  cooldownRemaining,
  createQueue,
  limitExhausted,
  metadataRejected,
  validFields,
} from "../src/core/uploads.ts";
const post = {
  edit: { id: "master", start: 1, end: 4, codec: "h264" as const, cap: 300 },
  server: "S",
  world: "W",
  title: "",
};
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

test("upload attempts are explicit, smaller on 413, and final only with a valid share URL", async () => {
  const outcomes = ["token", "limit", "network"];
  const caps: number[] = [];
  const queue = createQueue({
    async publish(_, publication, report) {
      caps.push(publication.edit.cap);
      report(100);
      if (outcomes.length) throw outcomes.shift();
      return "https://fullmoon.ink/clips/clp_0123456789abcdef";
    },
    async cancel() {},
  });
  queue.add(post);
  for (const error of ["token", "limit", "network"]) {
    assert.equal(queue.snapshot()[0].percent, 99);
    await flush();
    const j = queue.snapshot()[0];
    assert.equal(j.error, error);
    assert.equal(j.url, undefined);
    queue.retry(j);
    queue.retry(j);
  }
  await flush();
  assert.equal(queue.snapshot()[0].percent, 100);
  queue.retry(queue.snapshot()[0]);
  assert.deepEqual(caps, [300, 300, 25, 25]);
});

test("queued and in-flight cancellation, late native acknowledgement and restart do not repost", async () => {
  let saved = "";
  const store = {
    getItem: () => saved,
    setItem: (_: string, s: string) => {
      saved = s;
    },
  };
  let calls = 0,
    stop: () => void,
    ack: (n: number) => void;
  const transport = {
    publish(_: string, __: unknown, report: (n: number) => void) {
      calls++;
      ack = report;
      return new Promise<string>((_, reject) => {
        stop = () => reject("cancelled");
      });
    },
    async cancel() {
      stop();
    },
  };
  const queue = createQueue(transport, store);
  queue.add(post);
  queue.add(post);
  const restarted = createQueue(transport, store);
  assert.deepEqual(
    restarted.snapshot().map((j) => j.error),
    ["interrupted", "interrupted"],
  );
  queue.cancel(queue.snapshot()[1]);
  queue.cancel(queue.snapshot()[0]);
  ack!(0);
  await flush();
  assert.deepEqual(
    queue.snapshot().map((j) => j.state),
    ["cancelled", "cancelled"],
  );
  assert.equal(calls, 1);
});

test("a Wayland session points at the portal prompt or X11 instead of blaming the network", () => {
  const english = flatten(en.clips, "clips");
  const korean = flatten(ko.clips, "clips");
  assert.match(english["clips.wayland"] ?? "", /Wayland/);
  assert.match(english["clips.wayland"] ?? "", /X11/);
  assert.match(english["clips.wayland"] ?? "", /portal/);
  assert.match(korean["clips.wayland"] ?? "", /Wayland/);
  assert.match(korean["clips.wayland"] ?? "", /X11/);
  assert.match(korean["clips.wayland"] ?? "", /포털/);
  assert.doesNotMatch(
    english["clips.wayland"] ?? "",
    /permission|network/i,
    "the Wayland message must not repeat the permission/network advice",
  );
  assert.match(screen, /status\.message === "wayland"/);
  assert.match(screen, /clips\.wayland/);
});

test("a cancelled screen-sharing prompt is its own message and points back at the capture button", () => {
  const english = flatten(en.clips, "clips");
  const korean = flatten(ko.clips, "clips");
  assert.match(english["clips.waylandCancelled"] ?? "", /cancelled/i);
  assert.match(english["clips.waylandCancelled"] ?? "", /resume capture/i);
  assert.match(korean["clips.waylandCancelled"] ?? "", /취소/);
  assert.match(korean["clips.waylandCancelled"] ?? "", /캡처 시작/);
  assert.doesNotMatch(
    english["clips.waylandCancelled"] ?? "",
    /permission|network/i,
    "cancelling the prompt is not a permission or network failure",
  );
  assert.match(screen, /status\.message === "wayland-cancelled"/);
  assert.match(screen, /clips\.waylandCancelled/);
});

test("the connect token field submits on a plain Enter and leaves a composing Enter to the IME", () => {
  assert.match(social, /import \{ composing \} from "\.\.\/core\/keys"/);
  assert.match(social, /if \(composing\(e\) \|\| e\.key !== "Enter"\) return;/);
  assert.match(social, /if \(busy \|\| locked \|\| !token\.trim\(\)\) return;/);
  assert.match(social, /e\.preventDefault\(\);/);
  assert.match(social, /void save\(token\.trim\(\)\);/);
  assert.doesNotMatch(
    social,
    /onKeyDown=\{\(e\) => e\.key === "Enter" && void save/,
    "a bare Enter keydown would submit mid-composition",
  );
  assert.doesNotMatch(social, /onKeyDown=\{\(e\) => void save\(/);
});

test("the publish fields submit on a plain Enter and leave a composing Enter to the IME", () => {
  const start = social.indexOf("export function PublishForm(");
  const end = social.indexOf("export function ClipConnection(", start);
  assert.ok(start > 0 && end > start, "PublishForm is not delimited");
  const publish = social.slice(start, end);
  assert.match(
    publish,
    /function onEnter\(e: ReactKeyboardEvent<HTMLInputElement>\)/,
  );
  assert.match(publish, /if \(composing\(e\) \|\| e\.key !== "Enter"\) return;/);
  assert.match(publish, /const ready =\n\s+!duplicate &&\n\s+\(pubg\n\s+\? map\.trim\(\)\.length > 0 && gameMode\.trim\(\)\.length > 0\n\s+: server\.trim\(\)\.length > 0 && world\.trim\(\)\.length > 0\);/);
  assert.match(publish, /if \(!ready\) return;/);
  assert.match(publish, /e\.preventDefault\(\);\n\s+submit\(\);/);
  assert.equal(
    publish.match(/onKeyDown=\{onEnter\}/g)?.length,
    5,
    "title, map, game mode, server and world all need the IME-safe Enter handler",
  );
  assert.match(publish, /disabled=\{duplicate \|\| !ready\}/);
  assert.doesNotMatch(publish, /onKeyDown=\{\(e\) => submit\(\)\}/);
});

test("the clips hotkey field saves on a plain Enter and leaves a composing Enter to the IME", () => {
  assert.match(screen, /import \{ composing \} from "\.\.\/core\/keys"/);
  assert.match(screen, /if \(composing\(e\) \|\| e\.key !== "Enter"\) return;/);
  assert.match(screen, /if \(saving \|\| !validDraft\) return;/);
  assert.match(screen, /void saveSettings\(\);/);
  assert.doesNotMatch(screen, /onKeyDown=\{\(e\) => void saveSettings\(\)\}/);
});

test("a settings save failure only blames the hotkey when the core says so", () => {
  const rust = source("src-tauri/src/clips.rs");
  assert.match(
    rust,
    /parse_hotkey\(&settings\.hotkey\)\.map_err\(\|_\| Error::Invalid\("hotkey"\.into\(\)\)\)\?;/,
  );
  const start = screen.indexOf("const saveSettings = async () => {");
  assert.ok(start > 0, "saveSettings is missing");
  const end = screen.indexOf("const patchDraft", start);
  assert.ok(end > start, "saveSettings block is not delimited");
  const body = screen.slice(start, end);
  assert.match(
    body,
    /String\(e\) === "hotkey" \? "clips\.invalid" : "clips\.settingsSaveError"/,
  );
  assert.ok(flatten(ko.clips, "clips")["clips.settingsSaveError"]);
  assert.ok(flatten(en.clips, "clips")["clips.settingsSaveError"]);
});

test("a refused clipboard write focuses the share link for manual copying", () => {
  assert.match(social, /import \{[\s\S]*?useRef[\s\S]*?\} from "react";/);
  const start = social.indexOf("function ShareLink(");
  assert.ok(start > 0, "ShareLink is missing");
  const end = social.indexOf("export function UploadQueue", start);
  assert.ok(end > start, "ShareLink block is not delimited");
  const body = social.slice(start, end);
  assert.match(body, /const link = useRef<HTMLInputElement>\(null\);/);
  assert.match(body, /ref=\{link\}/);
  assert.match(body, /catch \{\n\s+link\.current\?\.focus\(\);\n\s+toast\("info", t\("clips\.copyManual"\)\);/);
});

test("an upload 503 is reported as temporarily unavailable instead of a lost network response", async () => {
  const rust = source("src-tauri/src/social.rs");
  assert.match(rust, /401 => return Err\(invalid\("token"\)\),/);
  assert.match(rust, /413 => return Err\(invalid\("limit"\)\),/);
  assert.match(rust, /400 \| 415 => return Err\(invalid\("metadata"\)\),/);
  assert.match(rust, /503 => return Err\(invalid\("unavailable"\)\),/);
  const uploads = source("src/core/uploads.ts");
  assert.match(uploads, /"unavailable"/);
  assert.ok(flatten(ko.clips, "clips")["clips.unavailable"]);
  assert.ok(flatten(en.clips, "clips")["clips.unavailable"]);

  const caps: number[] = [];
  const queue = createQueue({
    async publish(_, publication, report) {
      caps.push(publication.edit.cap);
      report(100);
      if (caps.length === 1) throw "unavailable";
      return "https://fullmoon.ink/clips/clp_0123456789abcdef";
    },
    async cancel() {},
  });
  queue.add(post);
  await flush();
  assert.equal(queue.snapshot()[0].error, "unavailable");
  queue.retry(queue.snapshot()[0]);
  await flush();
  assert.equal(queue.snapshot()[0].state, "done");
  assert.deepEqual(caps, [300, 300]);
});

test("a cancelled upload stays cancelled after a restart instead of becoming interrupted", () => {
  const saved = JSON.stringify([
    { id: "j-cancelled", state: "cancelled", percent: 0, publication: post },
    { id: "j-working", state: "working", percent: 40, publication: post },
  ]);
  const store = { getItem: () => saved, setItem: () => {} };
  const queue = createQueue(
    { async publish() { return ""; }, async cancel() {} },
    store,
  );
  const [cancelled, working] = queue.snapshot();
  assert.equal(cancelled.state, "cancelled");
  assert.equal(cancelled.error, undefined);
  assert.equal(cancelled.url, undefined);
  assert.equal(working.state, "failed");
  assert.equal(working.error, "interrupted");
  assert.equal(working.url, undefined);
});

test("a saved clip setting still reports success when the status refresh fails", () => {
  const start = screen.indexOf("const saveSettings = async () => {");
  assert.ok(start > 0, "saveSettings is missing");
  const end = screen.indexOf("const patchDraft", start);
  assert.ok(end > start, "saveSettings block is not delimited");
  const body = screen.slice(start, end);
  assert.match(body, /await syncStatus\(\);/);
  assert.match(body, /toast\("success", t\("clips\.settingsSaved"\)\);/);
  assert.doesNotMatch(
    body,
    /setStatus\(await core\.clips_status\(\)\)/,
    "an awaited status refresh would turn a saved setting into an error toast",
  );
  const syncStart = screen.indexOf("const syncStatus = useCallback");
  assert.ok(syncStart > 0, "syncStatus is missing");
  const sync = screen.slice(syncStart, screen.indexOf("useEffect", syncStart));
  assert.match(
    sync,
    /try \{[\s\S]*?setStatus\(await core\.clips_status\(\)\);[\s\S]*?\} catch \{[\s\S]*?setStatusStale\(true\);/,
    "syncStatus must swallow a status-refresh failure after the setting has already saved",
  );
});

test("a failed clip settings read retries from the setup toggle instead of opening an empty panel", () => {
  assert.match(screen, /aria-expanded=\{setupOpen && draft !== null\}/);
  const start = screen.indexOf('className="clip-setup-toggle"');
  assert.ok(start > 0, "the setup toggle is missing");
  const end = screen.indexOf("</button>", start);
  const body = screen.slice(start, end);
  assert.match(body, /if \(settings\) \{\n\s+setDraft\(settings\);\n\s+setSetupOpen\(true\);/);
  assert.match(body, /core\s*\.clips_settings_get\(\)/);
  assert.match(body, /\.then\(\(cfg\) => \{/);
  assert.match(body, /setSettings\(cfg\);/);
  assert.match(body, /catch\(\(\) => toast\("error", t\("clips\.settingsError"\)\)\)/);
});

test("a clip list read failure offers a persistent retry instead of claiming the library is empty", () => {
  const start = screen.indexOf("const refresh = useCallback(async () => {");
  assert.ok(start > 0, "refresh is missing");
  const end = screen.indexOf("useEffect(() => {", start);
  assert.ok(end > start, "refresh block is not delimited");
  const body = screen.slice(start, end);
  assert.match(body, /Promise\.allSettled\(\[/);
  assert.match(body, /if \(list\.status === "fulfilled"\) setClips\(list\.value\);/);
  assert.match(body, /if \(state\.status === "fulfilled"\) setStatus\(state\.value\);/);
  assert.match(body, /setLoadFailed\(list\.status === "rejected"\);/);
  const errorStart = screen.indexOf("loadFailed && clips.length === 0");
  assert.ok(errorStart > 0, "the list failure branch is missing");
  const errorEnd = screen.indexOf(") : clips.length === 0 ?", errorStart);
  assert.ok(errorEnd > errorStart, "the list failure branch is not delimited");
  const branch = screen.slice(errorStart, errorEnd);
  assert.match(branch, /clips\.loadErrorHint/);
  assert.match(branch, /clips\.reload/);
  assert.match(branch, /onClick=\{\(\) => void refresh\(\)\}/);
  const korean = flatten(ko.clips, "clips");
  const english = flatten(en.clips, "clips");
  assert.ok(korean["clips.loadErrorHint"] && korean["clips.reload"]);
  assert.ok(english["clips.loadErrorHint"] && english["clips.reload"]);
});

test("the clip editor's external-open fallback reports a failure instead of dropping it", () => {
  assert.match(
    editor,
    /core\s*\.clips_open\(clip\.id\)\s*\.catch\(\(\) => \{\s*toast\("error", t\("clips\.openError"\)\);\s*\}\)/,
  );
  assert.doesNotMatch(editor, /onClick=\{\(\) => void core\.clips_open\(clip\.id\)\}/);
});

/* The user-facing clip doc and README are part of the feature: they must not
   keep claiming that uploads/sharing do not exist, and every clip command the
   Rust core actually registers has to be documented. */
const repoFile = (path: string) =>
  readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");

test("the editor disables copy and share outside the core's 0.25..600 s trim bound", () => {
  assert.match(
    editor,
    /const validRange = length > 0 && end - start >= 0\.25 && end - start <= 600;/,
  );
  assert.match(editor, /disabled=\{!isRealCore \|\| !validRange\}/);
  assert.match(editor, /disabled=\{busy \|\| !isRealCore \|\| !validRange\}/);
  assert.match(
    source("src-tauri/src/editor.rs"),
    /!\(0\.25\.\.=600\.\)\.contains\(&\(self\.end - self\.start\)\)/,
  );
  assert.match(
    repoFile("docs/CLIPS.md"),
    /\*\*copy\*\* and\n\s+\*\*share\*\* both stay disabled outside that range/,
  );
});

test("the clip docs describe the shipped capture, upload and Discord surface", () => {
  const doc = repoFile("docs/CLIPS.md");
  const readme = repoFile("README.md");
  const main = source("src-tauri/src/main.rs");

  const registered = [
    ...new Set(
      [...main.matchAll(/(?:commands|social|editor)::(clips_[a-z_]+)/g)].map(
        (m) => m[1],
      ),
    ),
  ].sort();
  assert.equal(
    registered.length,
    22,
    `expected 22 registered clip commands, found ${registered.join(", ")}`,
  );
  for (const name of registered) {
    assert.match(doc, new RegExp(`\`${name}`), `docs/CLIPS.md does not document ${name}`);
  }

  for (const needle of [
    "clips://saved",
    "clips://error",
    "clips.uploads.v2",
    "dev.fullmoon.launcher.clips",
    "https://fullmoon.ink/api/clips",
    "https://fullmoon.ink/clips/",
    "Discord",
    "H.264",
    "413",
    "503",
    "OS credential vault",
  ]) {
    assert.ok(doc.includes(needle), `docs/CLIPS.md is missing "${needle}"`);
  }

  assert.doesNotMatch(
    doc,
    /there is no upload, cloud, social sharing/i,
    "docs/CLIPS.md still claims the clip surface cannot upload or share",
  );
  assert.doesNotMatch(
    doc,
    /Next slice \(planned, not implemented\)/i,
    "docs/CLIPS.md still carries the pre-implementation next-slice plan",
  );
  assert.doesNotMatch(
    doc,
    /This slice attaches to the user's existing OBS WebSocket/i,
    "docs/CLIPS.md still requires the player to configure OBS by hand",
  );

  assert.match(readme, /\[docs\/CLIPS\.md\]\(\.\/docs\/CLIPS\.md\)/);
  assert.match(readme, /clip SNS/);
  assert.match(readme, /Discord/);
  assert.doesNotMatch(
    readme,
    /OBS replay-buffer prerequisites/,
    "README still advertises manual OBS prerequisites",
  );
});

test("a clip held by an unfinished upload explains the block instead of a dead disabled delete button", () => {
  const cardStart = screen.indexOf("function ClipCard(");
  assert.ok(cardStart > 0, "ClipCard is missing");
  const card = screen.slice(cardStart, screen.indexOf("export function ClipsScreen(", cardStart));
  assert.doesNotMatch(
    card,
    /disabled=\{locked\}/,
    "a native disabled icon cannot be focused or clicked to explain why delete is held",
  );
  assert.match(card, /aria-disabled=\{locked \|\| undefined\}/);
  assert.match(card, /label=\{t\(clip\.pinned \? "clips\.pinnedKeep" : locked \? "clips\.keep" : "clips\.delete"\)\}/);

  assert.match(
    screen,
    /const uploadHoldsClip = \(id: string\) =>\n\s+jobs\.some\(\(j\) => j\.publication\.edit\.id === id && j\.state !== "done"\);/,
  );
  assert.match(screen, /locked=\{Boolean\(clip\.pinned\) \|\| uploadHoldsClip\(clip\.id\)\}/);
  assert.match(
    screen,
    /onDelete=\{\(id\) => \{[\s\S]*?\?\.pinned[\s\S]*?uploadHoldsClip\(id\)[\s\S]*?clips\.pinnedKeep[\s\S]*?clips\.keep[\s\S]*?return;[\s\S]*?setConfirmId\(id\);/,
  );

  const korean = flatten(ko.clips, "clips");
  const english = flatten(en.clips, "clips");
  assert.ok(korean["clips.keep"], "ko needs the keep copy for the click explanation");
  assert.ok(english["clips.keep"], "en needs the keep copy for the click explanation");

  const uiCss = source("src/styles/ui.css");
  assert.match(
    uiCss,
    /\.iconbtn\[aria-disabled="true"\]\s*\{[^}]*opacity[^}]*cursor:\s*not-allowed/,
    "aria-disabled icon buttons must still look held",
  );
  assert.match(uiCss, /\.iconbtn\[aria-disabled="true"\]:hover\s*\{[^}]*background:\s*transparent/);
});

test("switching the clip SNS account inside the publish form can be cancelled without losing the form", () => {
  const connectStart = social.indexOf("function Connect(");
  const connectEnd = social.indexOf("export function PublishForm(", connectStart);
  assert.ok(connectStart > 0 && connectEnd > connectStart, "Connect is not delimited");
  const connect = social.slice(connectStart, connectEnd);
  assert.match(connect, /onCancel\?: \(\) => void;/);
  assert.match(
    connect,
    /\{onCancel && \(\n\s+<Button disabled=\{busy\} variant="ghost" onClick=\{onCancel\}>\n\s+\{t\("common\.cancel"\)\}\n\s+<\/Button>\n\s+\)\}/,
    "Connect must render a cancel control only when the caller allows going back",
  );

  const publishStart = social.indexOf("export function PublishForm(");
  const publishEnd = social.indexOf("export function ClipConnection(", publishStart);
  assert.ok(publishStart > 0 && publishEnd > publishStart, "PublishForm is not delimited");
  const publish = social.slice(publishStart, publishEnd);
  assert.match(publish, /const \[changing, setChanging\] = useState\(false\);/);
  assert.match(publish, /: connected === false \|\| changing \? \(\n\s+<Connect\n\s+onSave=\{\(\) => \{\n\s+setChanging\(false\);\n\s+setConnected\(true\);\n\s+\}\}\n\s+onCancel=\{connected \? \(\) => setChanging\(false\) : undefined\}\n\s+\/>/);
  assert.match(
    publish,
    /<Button variant="ghost" onClick=\{\(\) => setChanging\(true\)\}>\n\s+\{t\("clips\.change"\)\}/,
  );
  assert.doesNotMatch(
    publish,
    /onClick=\{\(\) => setConnected\(false\)\}/,
    "switch account must not tear the publish form down without a way back",
  );

  assert.ok(
    flatten(ko)["common.cancel"] && flatten(en)["common.cancel"],
    "both dictionaries keep the shared cancel copy",
  );
});

test("a 413 at the smallest cap stops offering a retry that would repost the same size", async () => {
  const caps: number[] = [];
  const queue = createQueue({
    async publish(_, publication) {
      caps.push(publication.edit.cap);
      throw "limit";
    },
    async cancel() {},
  });
  queue.add({ ...post, edit: { ...post.edit, cap: 300 } });
  const job = () => queue.snapshot()[0];
  await flush();
  for (let i = 0; i < 3; i++) {
    queue.retry(job());
    await flush();
  }
  assert.deepEqual(caps, [300, 25, 10, 8]);
  const exhausted = job();
  assert.equal(exhausted.error, "limit");
  assert.equal(limitExhausted(exhausted), true);
  queue.retry(exhausted);
  queue.retry(job());
  await flush();
  assert.deepEqual(caps, [300, 25, 10, 8], "an exhausted 413 must not repost at 8 MB again");
  assert.equal(job().state, "failed");
  assert.equal(job().error, "limit");

  const netCaps: number[] = [];
  const netQueue = createQueue({
    async publish(_, publication) {
      netCaps.push(publication.edit.cap);
      throw "network";
    },
    async cancel() {},
  });
  netQueue.add({ ...post, edit: { ...post.edit, cap: 8 } });
  await flush();
  netQueue.retry(netQueue.snapshot()[0]);
  await flush();
  assert.deepEqual(netCaps, [8, 8], "a non-413 failure at the smallest cap still retries");

  assert.match(social, /limitExhausted,/);
  assert.match(social, /const exhausted = limitExhausted\(j\);/);
  assert.match(social, /const blocked = exhausted;/);
  assert.match(social, /\) : blocked \? null : cooling \? \(\n\s+<Button size="sm" disabled>/);
});

test("a failed capture-status poll marks the last-known badges stale instead of keeping them fresh", () => {
  assert.match(
    screen,
    /const \[statusStale, setStatusStale\] = useState\(false\);/,
  );
  assert.match(
    screen,
    /const syncStatus = useCallback\(async \(\) => \{[\s\S]*?setStatus\(await core\.clips_status\(\)\);[\s\S]*?setStatusStale\(false\);[\s\S]*?\} catch \{[\s\S]*?setStatusStale\(true\);/,
  );
  const pollStart = screen.indexOf("window.setInterval");
  const pollEnd = screen.indexOf("const offSaved", pollStart);
  assert.ok(pollStart > 0 && pollEnd > pollStart, "the status poll is missing");
  const poll = screen.slice(pollStart, pollEnd);
  assert.match(poll, /void syncStatus\(\);/);
  assert.match(screen, /data-stale=\{statusStale \? "true" : undefined\}/);
  assert.match(
    screen,
    /className="clip-status-message clip-status-stale"[\s\S]*?role="alert"/,
  );
  assert.match(
    screen,
    /t\(status \? "clips\.statusStale" : "clips\.statusUnknown"\)/,
  );
  assert.match(
    screen,
    /if \(list\.status === "rejected"\) \{\n\s+toast\("error", t\("clips\.loadError"\)\);/,
  );
  assert.doesNotMatch(
    screen,
    /if \(list\.status === "rejected" \|\| state\.status === "rejected"\)/,
    "a status hiccup must not be reported as a clip-list failure",
  );

  for (const dict of [ko.clips, en.clips]) {
    assert.ok(dict.statusStale, "both dictionaries need the stale-status copy");
    assert.ok(dict.statusUnknown, "both dictionaries need the unknown-status copy");
  }
  assert.match(
    source("src/styles/screens.css"),
    /\.clip-status\[data-stale="true"\]\s*\{\s*box-shadow:\s*inset 0 0 0 1px var\(--color-status-warn\);\s*\}/,
  );
});

test("a successful manual capture toggle clears the stale banner before the next poll", () => {
  const start = screen.indexOf("const toggleReplay = async (start: boolean) => {");
  assert.ok(start > 0, "toggleReplay is missing");
  const end = screen.indexOf("const saveSettings", start);
  assert.ok(end > start, "toggleReplay block is not delimited");
  const body = screen.slice(start, end);

  assert.match(
    body,
    /start\s*\n\s*\? await core\.clips_replay_start\(\)\s*\n\s*: await core\.clips_replay_stop\(\),/,
  );
  assert.match(body, /setStatus\(/);
  const statusAt = body.indexOf("setStatus(");
  const staleAt = body.indexOf("setStatusStale(false)");
  const catchAt = body.indexOf("} catch {");
  assert.ok(statusAt > 0, "toggleReplay must set the fresh status");
  assert.ok(staleAt > statusAt, "a fresh toggle status must clear the stale flag");
  assert.ok(catchAt > staleAt, "only a successful toggle clears the stale flag");
  assert.doesNotMatch(body, /setStatusStale\(true\)/);
});

test("a stale capture-status badge re-reads status before saving instead of trusting last-known state", () => {
  const start = screen.indexOf("const saveNow = async () => {");
  assert.ok(start > 0, "saveNow is missing");
  const end = screen.indexOf("const toggleReplay", start);
  assert.ok(end > start, "saveNow block is not delimited");
  const body = screen.slice(start, end);

  assert.match(body, /if \(statusStale\) \{/);
  assert.match(
    body,
    /const live = await core\.clips_status\(\)\.catch\(\(\) => null\);/,
  );
  assert.match(
    body,
    /if \(!live\) \{[\s\S]*?toast\("error", t\("clips\.statusUnknown"\)\);[\s\S]*?return;[\s\S]*?\}/,
  );
  assert.match(
    body,
    /if \(!live\.replayBufferActive\) \{[\s\S]*?toast\("error", t\("clips\.notReady"\)\);[\s\S]*?return;[\s\S]*?\}/,
  );
  assert.match(body, /setStatus\(live\);/);
  assert.match(body, /setStatusStale\(false\);/);

  const statusAt = body.indexOf("await core.clips_status()");
  const saveAt = body.indexOf("await core.clips_save()");
  assert.ok(statusAt > 0, "a stale save must re-read capture status");
  assert.ok(saveAt > statusAt, "the status re-check must precede clips_save");
  assert.ok(
    body.indexOf('t("clips.statusUnknown")') < saveAt &&
      body.indexOf('t("clips.notReady")') < saveAt,
    "an unverified or inactive capture must not reach clips_save",
  );

  for (const dict of [ko.clips, en.clips]) {
    assert.ok(dict.notReady, "both dictionaries need the capture-not-running copy");
  }
  assert.match(repoFile("docs/CLIPS.md"), /re-reads `clips_status` first/);
});

test("a metadata rejection can be corrected and retried in place without dismissing the row", async () => {
  const calls: Array<{ server: string; world: string; title: string }> = [];
  let accept = false;
  const queue = createQueue({
    async publish(_, publication) {
      calls.push({
        server: publication.server,
        world: publication.world,
        title: publication.title,
      });
      if (!accept) throw "metadata";
      return "https://fullmoon.ink/clips/clp_0123456789abcdef";
    },
    async cancel() {},
  });
  queue.add({ ...post, server: "S", world: "W", title: "bad fields" });
  await flush();
  const rejected = queue.snapshot()[0];
  assert.equal(rejected.state, "failed");
  assert.equal(rejected.error, "metadata");
  assert.equal(metadataRejected(rejected), true);
  assert.deepEqual(rejected.rejected, { server: "S", world: "W", title: "bad fields" });

  assert.equal(queue.retry(rejected), false);
  assert.equal(queue.retry(rejected, { title: "bad fields" }), false);
  assert.equal(queue.retry(rejected, { title: "  bad fields  " }), false);
  await flush();
  assert.deepEqual(calls.map((c) => c.title), ["bad fields"], "the same metadata must not be posted again");

  assert.equal(queue.retry(rejected, { title: "x".repeat(81) }), false);
  assert.equal(queue.retry(rejected, { server: "   " }), false);
  assert.equal(queue.retry(rejected, { world: "w".repeat(61) }), false);
  await flush();
  assert.equal(calls.length, 1, "an invalid edit is never posted");

  accept = true;
  assert.equal(queue.retry(rejected, { title: "fixed title" }), true);
  await flush();
  assert.equal(queue.snapshot()[0].state, "done");
  assert.deepEqual(calls[1], { server: "S", world: "W", title: "fixed title" });

  /* A restart of an old metadata failure has no snapshot; its stored fields
     still have to stay blocked until the player edits them. */
  let saved = "";
  const store = {
    getItem: () => saved,
    setItem: (_: string, v: string) => {
      saved = v;
    },
  };
  saved = JSON.stringify([
    { id: "old", publication: post, state: "failed", percent: 0, error: "metadata" },
  ]);
  let oldCalls = 0;
  const old = createQueue(
    {
      async publish() {
        oldCalls++;
        return "https://fullmoon.ink/clips/clp_0123456789abcdef";
      },
      async cancel() {},
    },
    store,
  );
  assert.equal(metadataRejected(old.snapshot()[0]), true);
  assert.equal(old.retry(old.snapshot()[0]), false);
  await flush();
  assert.equal(oldCalls, 0);
  assert.equal(old.retry(old.snapshot()[0], { title: "corrected" }), true);
  await flush();
  assert.equal(oldCalls, 1);

  /* A different field also unlocks the retry; a 503 stays manually retryable. */
  assert.equal(validFields({ server: "S", world: "W", title: "" }), true);
  assert.equal(validFields({ server: "", world: "W", title: "t" }), false);
  let tries = 0;
  const transient = createQueue({
    async publish() {
      tries++;
      if (tries === 1) throw "unavailable";
      return "https://fullmoon.ink/clips/clp_0123456789abcdef";
    },
    async cancel() {},
  });
  transient.add(post);
  await flush();
  assert.equal(transient.snapshot()[0].error, "unavailable");
  assert.equal(transient.retry(transient.snapshot()[0]), true);
  await flush();
  assert.equal(tries, 2, "a 503 remains manually retryable");
  assert.equal(transient.snapshot()[0].state, "done");

  assert.match(social, /metadataRejected,/);
  assert.match(social, /const rejected = metadataRejected\(j\);/);
  assert.match(social, /function EditUpload\(/);
  assert.match(social, /uploads\.retry\(job, fields\)/);
  assert.match(social, /t\("clips\.editFields"\)/);
  assert.match(social, /t\("clips\.saveRetry"\)/);
  assert.equal(flatten(ko.clips, "clips")["clips.metadata"]?.includes("지우고 다시 공유"), false);
  assert.ok(flatten(ko.clips, "clips")["clips.editFields"]);
  assert.ok(flatten(en.clips, "clips")["clips.editFields"]);
});

test("a 429 upload cooldown blocks early retries and survives a restart", async () => {
  const rust = source("src-tauri/src/social.rs");
  assert.match(rust, /429 => \{/);
  assert.match(rust, /reqwest::header::RETRY_AFTER/);
  assert.match(rust, /clamp\(1, 600\)/);
  assert.match(rust, /unwrap_or\(60\)/);
  assert.match(rust, /invalid\(&format!\("rate:\{wait\}"\)\)/);

  let clock = 5_000_000;
  let tries = 0;
  let saved = "";
  const store = {
    getItem: () => saved,
    setItem: (_: string, value: string) => {
      saved = value;
    },
  };
  const transport = {
    async publish() {
      tries++;
      if (tries === 1) throw "rate:30";
      return "https://fullmoon.ink/clips/clp_0123456789abcdef";
    },
    async cancel() {},
  };
  const queue = createQueue(transport, store, () => clock);
  queue.add(post);
  await flush();
  const limited = queue.snapshot()[0];
  assert.equal(limited.state, "failed");
  assert.equal(limited.error, "rate");
  assert.equal(limited.retryAt, clock + 30_000);
  assert.equal(cooldownRemaining(limited, clock), 30_000);
  assert.equal(queue.retry(limited), false);
  assert.equal(queue.retry(queue.snapshot()[0]), false);
  await flush();
  assert.equal(tries, 1, "a rate-limited upload must not be reposted during its cooldown");

  const restarted = createQueue(transport, store, () => clock);
  assert.equal(restarted.snapshot()[0].error, "rate");
  assert.equal(restarted.snapshot()[0].retryAt, clock + 30_000);
  assert.equal(restarted.retry(restarted.snapshot()[0]), false);
  await flush();
  assert.equal(tries, 1);

  clock += 30_000;
  assert.equal(restarted.retry(restarted.snapshot()[0]), true);
  await flush();
  assert.equal(tries, 2);
  assert.equal(restarted.snapshot()[0].state, "done");
  assert.equal(restarted.snapshot()[0].retryAt, undefined);

  let zero = 0;
  const bare = createQueue(
    {
      async publish() {
        throw "rate";
      },
      async cancel() {},
    },
    undefined,
    () => zero,
  );
  bare.add(post);
  await flush();
  assert.equal(bare.snapshot()[0].retryAt, 60_000, "a bare 429 uses the one-minute default");

  const capped = createQueue(
    {
      async publish() {
        throw "rate:9999";
      },
      async cancel() {},
    },
    undefined,
    () => zero,
  );
  capped.add(post);
  await flush();
  assert.equal(capped.snapshot()[0].retryAt, 600_000, "Retry-After is clamped to 600 s");

  assert.match(social, /cooldownRemaining,/);
  assert.match(social, /const wait = cooldownRemaining\(j, now\);/);
  assert.match(social, /const cooling = wait > 0;/);
  assert.match(social, /const statusKey = clipJobStatusKey\(j, game\.state, cooling\);/);
  assert.equal(
    clipJobStatusKey({ state: "failed", percent: 0, error: "rate" }, "idle", true),
    "clips.rateWait",
  );
  assert.equal(
    clipJobStatusKey({ state: "failed", percent: 0, error: "rate" }, "idle", false),
    "clips.rateReady",
  );
  assert.match(social, /disabled=\{!ready\}/);
  assert.ok(flatten(ko.clips, "clips")["clips.rate"]);
  assert.ok(flatten(ko.clips, "clips")["clips.rateWait"]);
  assert.ok(flatten(en.clips, "clips")["clips.rate"]);
  assert.ok(flatten(en.clips, "clips")["clips.rateWait"]);
});


test("PUBG clips keep game labels, replay metadata and the WebKit-safe preview fallback", () => {
  assert.match(bindings, /export type ClipGame = "minecraft" \| "pubg"/);
  assert.match(bindings, /"clips:\/\/pubg-event": \{ kind: string; confidence: number \}/);
  assert.match(bindings, /game: ClipGame/);
  assert.match(bindings, /clipStartUtc\?: string \| null/);
  assert.match(bindings, /replay\?: ClipReplayMeta \| null/);

  const video = source("src/core/video.ts");
  assert.match(video, /clips_preview_proxy/);
  assert.match(video, /URL\.createObjectURL\(new Blob/);
  assert.match(editor, /phase === "proxy" \? previewProxy\(clip\.id\) : preview\(clip\.id\)/);
  assert.match(editor, /proxyTried\.current = true/);
  assert.match(editor, /proxySrc\.current = true/);
  assert.match(editor, /phase === "proxy" && proxySrc\.current/);
  assert.match(editor, /className="clip-video-frame"/);
  assert.match(editor, /clips\.preparingPreview/);
  assert.match(
    editor,
    /phase === "failed" \? \([\s\S]*?role="alert"[\s\S]*?clips\.previewError[\s\S]*?clips\.external/,
    "the failed preview state must announce why the clip cannot play and keep the external-player action",
  );
  assert.match(editor, /core\.clips_open\(clip\.id\)\.catch\(/);
  assert.ok(en.clips.previewError, "en has clips.previewError");
  assert.ok(ko.clips.previewError, "ko has clips.previewError");
  assert.match(ko.clips.previewError, /(요\.|세요\.)$/);

  const selects = [...editor.matchAll(/<select\b[\s\S]*?<\/select>/g)];
  assert.ok(selects.length >= 2, "clip editor selects are missing");
  for (const select of selects) assert.match(select[0], /className="input"/);
});

test("PUBG clips expose game filters, replay fields and game-aware upload rows", () => {
  assert.match(screen, /const \[filter, setFilter\] = useState<"all" \| ClipGame>\("all"\)/);
  assert.match(screen, /clipGameLabel\(t, clip\.game\)/);
  assert.match(screen, /t\("clips\.games\.pubg"\)/);
  assert.match(screen, /data-game=\{option\.value\}/);
  assert.match(screen, /clipKindLabel\(t, clip\.events\[0\]\.kind\)/);
  assert.match(screen, /clipObsLabel\(t, obs\)/);

  assert.match(social, /const pubg = clip\.game === "pubg"/);
  assert.match(social, /function pubgClipStart\(clip: Clip, edit: Edit\): string/);
  assert.match(social, /t\("clips\.map"\)/);
  assert.match(social, /t\("clips\.gameMode"\)/);
  assert.match(social, /game: "pubg"/);
  assert.match(social, /clipStartUtc: pubgClipStart\(clip, edit\)/);
  assert.match(social, /clipGameLabel\(t, jobGame\)/);
  assert.match(social, /clipGameLabel\(t, clip\.game\)/);
  assert.match(social, /clipJobStatusKey\(j, game\.state, cooling\)/);
  assert.match(social, /clipConnectionErrorLabel\(t, error\)/);
  assert.match(social, /t\("clips\.map"\)[\s\S]*?t\("clips\.gameMode"\)/, "PUBG edit/upload forms render map and mode");
  assert.match(social, /value=\{map\}/);
  assert.match(social, /value=\{gameMode\}/);
  for (const text of [screen, editor, social]) {
    assert.doesNotMatch(text, /t\(`clips\.(obs|kinds|games)\.\$\{/);
  }
});

test("PUBG metadata rejections can be corrected in place", () => {
  assert.match(social, /validFields\(fields, pubg \? "pubg" : "minecraft"\)/);
  assert.match(social, /uploads\.retry\(job, fields\)/);
  assert.equal(validFields({ server: "", world: "", title: "", map: "Erangel", gameMode: "Squad" }, "pubg"), true);
  assert.equal(validFields({ server: "", world: "", title: "", map: "", gameMode: "Squad" }, "pubg"), false);
  assert.equal(validFields({ server: "", world: "", title: "", map: "Erangel", gameMode: "" }, "pubg"), false);
  assert.equal(validFields({ server: "S", world: "W", title: "" }), true);
});

test("storage and event settings default safely while private wiring stays stripped", () => {
  assert.deepEqual(clipSettingsView({ maxStorageGb: 2.5, retentionDays: 7, autoTrimEvents: false }), {
    enabled: true, automatic: true, hotkey: "F8", maxStorageGb: 2.5, retentionDays: 7, autoTrimEvents: false,
  });
  for (const bad of [NaN, Infinity, -1, 0, 10001]) assert.equal(clipSettingsView({ maxStorageGb: bad }).maxStorageGb, 10);
  for (const bad of [0, -1, 1.5, 36501]) assert.equal(clipSettingsView({ retentionDays: bad }).retentionDays, 30);
});

test("storage IPC is registered and automatic trimming is isolated from capture saving", () => {
  const main = source("src-tauri/src/main.rs");
  const native = source("src-tauri/src/commands.rs");
  const clipStorage = source("src-tauri/src/clip_storage.rs");
  const clipEvents = source("src-tauri/src/clip_events.rs");
  const clips = source("src-tauri/src/clips.rs");
  for (const name of ["clips_pin", "clips_storage_stats", "clips_cleanup", "clips_extract_event_clips", "clips_upload_holds"]) {
    assert.ok(main.includes(`commands::${name}`));
    assert.match(native, new RegExp(`pub async fn ${name}\\(`));
  }
  assert.match(clips, /captured && settings\.auto_trim_events && !clip\.events\.is_empty\(\)/);
  assert.match(clips, /clip_events::automatic\(settings\.clone\(\), clip\.clone\(\)\)/);
  assert.match(clipEvents, /tauri::async_runtime::spawn/);
  assert.match(clipEvents, /run_event_job/);
  assert.match(clipStorage, /QUEUE_READY/);
  assert.match(video, /uploads\.subscribe\(syncUploadProtection\)/);
  assert.match(video, /await uploadProtectionReady\(\)/);
  assert.match(screen, /await uploadProtectionReady\(\)/);
  assert.match(screen, /clips_storage_stats\(\)/);
  assert.match(screen, /<meter/);
  assert.match(screen, /aria-pressed=\{Boolean\(clip\.pinned\)\}/);
});
