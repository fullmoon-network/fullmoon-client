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
import { clipEventPayload, clipSettingsView } from "../src/core/clipView.ts";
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
const sidebar = source("src/components/Sidebar.tsx");
const palette = source("src/components/CommandPalette.tsx");
const app = source("src/App.tsx");
const store = source("src/state/store.tsx");
const editor = source("src/screens/ClipEditor.tsx");
const social = source("src/screens/ClipSocial.tsx");
const tauri = source("src/core/tauriCore.ts");
const ui = source("src/styles/ui.css");

const CLIP_METHODS = [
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

test("clip preview retries with a WebKit-safe proxy before giving up", () => {
  const video = source("src/core/video.ts");
  const styles = source("src/styles/screens.css");
  const tauri = source("src-tauri/tauri.conf.json");
  assert.match(video, /clips_preview_proxy/);
  assert.match(video, /URL\.createObjectURL\(new Blob/);
  assert.match(editor, /phase === "proxy" \? previewProxy\(clip\.id\) : preview\(clip\.id\)/);
  assert.match(editor, /proxyTried\.current = true/);
  assert.match(editor, /proxySrc\.current = true/);
  assert.match(editor, /phase === "proxy" && proxySrc\.current/);
  assert.match(editor, /className="clip-video-frame"/);
  assert.match(editor, /clips\.preparingPreview/);
  assert.match(styles, /\.clip-preview-loading\s*\{/);
  assert.match(tauri, /media-src[^"]*blob:/);
});

test("a failed clip preview explains itself and announces the error", () => {
  const styles = source("src/styles/screens.css");
  assert.match(
    editor,
    /phase === "failed" \? \([\s\S]*?role="alert"[\s\S]*?clips\.previewError[\s\S]*?clips\.external/,
    "the failed preview state must announce why the clip cannot play and keep the external-player action",
  );
  assert.match(
    editor,
    /core\.clips_open\(clip\.id\)\.catch\(/,
    "an external-player failure must be handled instead of leaking an unhandled rejection",
  );
  assert.match(styles, /\.clip-preview-failed\s*\{/);
  assert.ok(en.clips.previewError, "en has clips.previewError");
  assert.ok(ko.clips.previewError, "ko has clips.previewError");
  assert.match(
    ko.clips.previewError,
    /(요\.|세요\.)$/,
    "the preview failure copy stays polite 해요체",
  );
});

test("clip editor selects stay legible in the WebKitGTK Tauri webview", () => {
  const selects = [...editor.matchAll(/<select\b[\s\S]*?<\/select>/g)];
  assert.ok(selects.length >= 2, "clip editor selects are missing");
  for (const select of selects) {
    assert.match(select[0], /className="input"/);
  }
  const rule = ui.match(/select\.input\s*\{([^}]*)\}/)?.[1] ?? "";
  assert.ok(rule, "select.input has an explicit WebKit-safe rule");
  assert.match(rule, /-webkit-appearance:\s*none/);
  assert.match(rule, /(?:^|;)\s*appearance:\s*none/);
  assert.match(rule, /background-color:\s*var\(--surface\)/);
  assert.match(rule, /background-image:/);
  assert.match(rule, /color:\s*var\(--text\)/);
});

test("the clips screen is wired into navigation and the store", () => {
  assert.match(screen, /export function ClipsScreen/);
  assert.match(screen, /core\.clips_save\(\)/);
  assert.match(screen, /clips:\/\/saved/);
  assert.match(screen, /clips:\/\/error/);
  assert.match(sidebar, /\{ id: "clips", icon: "clips" \}/);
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
      /OBS|WebSocket|ffmpeg|password|비밀번호|패스워드|포트|ws:\/\/|127\.0\.0\.1|:4455/i,
    );
});

test("the English clip copy contains no Korean and no backend jargon", () => {
  const leaves = Object.values(flatten(en.clips));
  assert.ok(leaves.length >= 35);
  for (const text of leaves) {
    assert.doesNotMatch(text, /[\uac00-\ud7a3]/, `English copy leaked Korean: ${text}`);
    assert.doesNotMatch(text, /\bOBS\b|WebSocket|ffmpeg|127\.0\.0\.1|:4455|ws:\/\/|\bport\b|\bpassword\b|\bobs\b/i);
  }
  const editor = source("src/screens/ClipEditor.tsx");
  assert.doesNotMatch(editor, />H\.264|>HEVC<|>AV1</, "codec labels come from the dictionaries");
  assert.match(editor, /clips\.codecs\.h264/);
  assert.match(editor, /clips\.codecs\.hevc/);
  assert.match(editor, /clips\.codecs\.av1/);
});

test("clip failures never print raw core errors to the player", () => {
  assert.doesNotMatch(screen, /errText\(/, "Clips.tsx must map failures to friendly copy");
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

  assert.match(tauri, /clipSettingsView\(await this\.call<CoreClipSettings>\("clips_settings_get"\)\)/);
  assert.match(tauri, /clipSettingsView\(await this\.call<CoreClipSettings>\("clips_settings_set"/);
  assert.match(tauri, /clipEventPayload\(event, e\.payload\)/);

  const view = clipSettingsView({
    enabled: false,
    automatic: true,
    hotkey: "Ctrl+F9",
    obsUrl: "ws://127.0.0.1:4455",
    obsPassword: "unit-secret",
    ffmpegPath: "/usr/bin/ffmpeg",
  });
  assert.deepEqual(view, { enabled: false, automatic: true, hotkey: "Ctrl+F9" });
  assert.deepEqual(Object.keys(view).sort(), ["automatic", "enabled", "hotkey"]);

  assert.deepEqual(
    clipEventPayload("clips://error", {
      message: "OBS rejected the password at ws://127.0.0.1:4455",
    }),
    { message: "failed" },
  );
  assert.deepEqual(
    clipEventPayload("clips://pubg-event", { kind: "kill", confidence: 0.9 }),
    { kind: "kill", confidence: 0.9 },
  );

  const uiCopy = [screen, editor, social, store].join("\n");
  assert.doesNotMatch(uiCopy, /obsUrl|obsPassword|ffmpegPath|WebSocket|ffmpeg|ws:\/\/|127\.0\.0\.1|:4455/i);
  assert.doesNotMatch(uiCopy, /\bOBS\b/);
  for (const [name, text] of [
    ["Clips.tsx", screen],
    ["ClipEditor.tsx", editor],
    ["ClipSocial.tsx", social],
  ] as const) {
    assert.doesNotMatch(text, /errText\(/, `${name} must not print raw core errors`);
  }
});

test("unknown clip values fall back to localized copy instead of raw keys", () => {
  const tKo = (path: string) => flatten(ko)[path] ?? path;
  assert.equal(clipObsLabel(tKo, "connecting"), ko.clips.obs.disconnected);
  assert.equal(clipObsLabel(tKo, "error"), ko.clips.obs.error);
  assert.equal(clipKindLabel(tKo, "airdrop"), ko.clips.kinds.highlight);
  assert.equal(clipKindLabel(tKo, "kill"), ko.clips.kinds.kill);
  assert.equal(clipGameLabel(tKo, "valorant"), ko.clips.games.other);
  assert.equal(clipGameLabel(tKo, "pubg"), ko.clips.games.pubg);
  assert.equal(clipConnectionErrorLabel(tKo, "OBS password"), ko.clips.linkError);
  assert.equal(clipConnectionErrorLabel(tKo, "vault"), ko.clips.vault);
  assert.equal(
    clipJobStatusKey({ state: "failed", percent: 0, error: "OBS at ws://127.0.0.1:4455" }, "idle"),
    "clips.failed",
  );
  assert.equal(clipJobStatusKey({ state: "working", percent: 0 }, "running"), "clips.deferred");
  assert.equal(
    clipJobStatusKey({ state: "working", percent: 0, error: "limit" }, "idle"),
    "clips.tooLarge",
  );

  const badJobKey = clipJobStatusKey(
    { state: "failed", percent: 0, error: "OBS at ws://127.0.0.1:4455" },
    "idle",
  );
  assert.equal(badJobKey, "clips.failed");
  assert.ok(badJobKey in flatten(ko), "the upload status key resolves in the dictionary");
  assert.doesNotMatch(badJobKey, /OBS|ws:\/\/|4455|password/i);
  for (const label of [
    clipKindLabel(tKo, "airdrop"),
    clipObsLabel(tKo, "connecting"),
    clipGameLabel(tKo, "valorant"),
  ]) {
    assert.ok(!label.includes("clips."), `fallback leaked an i18n path: ${label}`);
    assert.ok(label.length > 0, "fallback copy is empty");
  }

  assert.match(screen, /clipObsLabel\(t, obs\)/);
  assert.match(screen, /clipKindLabel\(t, clip\.events\[0\]\.kind\)/);
  assert.match(screen, /clipGameLabel\(t, clip\.game\)/);
  assert.match(editor, /clipKindLabel\(t, kind\)/);
  assert.match(social, /clipGameLabel\(t, clip\.game\)/);
  assert.match(social, /clipGameLabel\(t, jobGame\)/);
  assert.match(social, /clipJobStatusKey\(j, game\.state\)/);
  assert.match(social, /clipConnectionErrorLabel\(t, error\)/);
  for (const text of [screen, editor, social]) {
    assert.doesNotMatch(text, /t\(`clips\.(obs|kinds|games)\.\$\{/);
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

import { createQueue } from "../src/core/uploads.ts";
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
