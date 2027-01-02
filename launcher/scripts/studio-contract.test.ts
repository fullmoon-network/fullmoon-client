/* Fullmoon Clip Studio — E1..E4 contract + behavioural tests.
 *
 * Covers the universal-editor requirements end to end without a browser:
 *   - non-destructive project model (tracks, clips, split, snap, ripple, history)
 *   - universal effects (keyframes/easing, PiP, chroma, blend, ducking, presets)
 *   - low-spec helpers (LRU/peak caches, proxy choice, virtualization, decode window)
 *   - export presets (YouTube 1080p/4K60, Shorts 9:16, Discord 8/25MB, Clip SNS, codecs)
 *   - UI wiring (2-step entry, media bin drag/drop, autosave/recovery, Studio controls)
 *   - Rust render contract (filter_complex_script, GPU-first/low priority, 2-pass, effects)
 *   - i18n parity for the Studio dictionary
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import en from "../src/i18n/en.ts";
import ko from "../src/i18n/ko.ts";
import * as model from "../src/studio/model.ts";
import * as projectFile from "../src/studio/projectFile.ts";
import { createRecoveryQueue } from "../src/studio/recoveryQueue.ts";
import { mediaElementHasAudio, webAudioRouteKeepsMediaClock } from "../src/studio/mediaProbe.ts";
import type { StudioAsset, StudioClip } from "../src/studio/types.ts";
import * as chroma from "../src/studio/chroma.ts";
import * as cache from "../src/studio/cache.ts";
import { createPlayheadClock } from "../src/studio/playhead.ts";
import * as previewSync from "../src/studio/previewSync.ts";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const bindings = source("src/core/bindings.ts");
const mock = source("src/core/mockCore.ts");
const tauri = source("src/core/tauriCore.ts");
const mainRs = source("src-tauri/src/main.rs");
const studioRs = source("src-tauri/src/studio.rs");
const clipEditor = source("src/screens/ClipEditor.tsx");
const clipStudio = source("src/screens/ClipStudio.tsx");
const timeline = source("src/screens/StudioTimeline.tsx");
const preview = source("src/screens/StudioPreview.tsx");
const inspector = source("src/screens/StudioInspector.tsx");
const studioCss = source("src/styles/studio.css");
const mediaTs = source("src/studio/media.ts");
const appTsx = source("src/App.tsx");

const STUDIO_COMMANDS = [
  "studio_project_save",
  "studio_project_list",
  "studio_project_load",
  "studio_project_delete",
  "studio_recovery_save",
  "studio_recovery_load",
  "studio_recovery_clear",
  "studio_media_import",
  "studio_media_preview",
  "studio_proxy",
  "studio_peaks",
  "studio_frame",
  "studio_render",
  "studio_render_cancel",
  "studio_preview_trim",
] as const;

function flatten(value: unknown, prefix = "", out: Record<string, string> = {}) {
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

/* ───────────────────────── contract wiring ───────────────────────── */

test("all 15 studio commands are declared, mocked, bridged and registered in Rust", () => {
  const section = bindings.slice(
    bindings.indexOf("// studio —"),
    bindings.indexOf("// event subscription"),
  );
  assert.ok(section.length > 0, "studio section missing from bindings.ts");
  for (const name of STUDIO_COMMANDS) {
    assert.match(section, new RegExp(`\\b${name}\\(`), `${name} missing from bindings.ts`);
    assert.match(mock, new RegExp(`async ${name}\\(`), `${name} missing from mockCore.ts`);
    assert.ok(tauri.includes(`"${name}"`), `${name} missing from tauriCore.ts invoke calls`);
    assert.match(mainRs, new RegExp(`studio::${name}`), `${name} not registered in main.rs`);
    assert.match(studioRs, new RegExp(`pub async fn ${name}\\(`), `${name} not implemented in studio.rs`);
  }
  const listed = section.split("\n").filter((line) => /studio_[a-z_]+\(/.test(line));
  assert.equal(listed.length, STUDIO_COMMANDS.length, "bindings studio surface drifted");
});

test("the 2-step editor entry is preserved: quick trim -> 고급 편집(Studio)", () => {
  assert.match(clipEditor, /data-clip-studio-open/);
  assert.match(clipEditor, /t\("studio\.open"\)/);
  assert.match(clipEditor, /<ClipStudio/);
  assert.match(clipEditor, /onShare=\{\(rendered\) =>/);
  assert.match(clipEditor, /<PublishForm\s+edit=\{publish\}/);
  // The quick trim/upload flow is still the default branch.
  assert.match(clipEditor, /t\("clips\.edit"\)/);
  assert.match(clipEditor, /t\("clips\.share"\)/);
  // Stress harness is mock-only and never replaces the real entry point.
  assert.match(appTsx, /!isRealCore/);
  assert.match(appTsx, /get\("studio"\) === "stress"/);
});

test("media bin accepts universal video/image/audio formats via picker and drag&drop", () => {
  const supported = [
    "mp4", "mov", "mkv", "webm", "m4v",
    "png", "jpg", "jpeg", "webp", "gif", "bmp",
    "mp3", "wav", "ogg", "oga", "m4a", "aac", "flac",
  ];
  for (const ext of supported) {
    assert.ok(
      mediaTs.includes(`"${ext}"`),
      `media extension ${ext} missing from STUDIO_MEDIA_EXTENSIONS`,
    );
    assert.ok(model.assetKindForMime(`sample.${ext}`) !== null, `assetKindForMime rejected .${ext}`);
  }
  assert.equal(model.assetKindForMime("a.mkv"), "video");
  assert.equal(model.assetKindForMime("a.webp"), "image");
  assert.equal(model.assetKindForMime("a.gif"), "image");
  assert.equal(model.assetKindForMime("a.bmp"), "image");
  assert.equal(model.assetKindForMime("a.ogg"), "audio");
  assert.equal(model.assetKindForMime("a.oga"), "audio");
  assert.equal(model.assetKindForMime("a.m4a"), "audio");
  assert.equal(model.assetKindForMime("a.aac"), "audio");
  assert.equal(model.assetKindForMime("a.flac"), "audio");
  assert.equal(model.assetKindForMime("a.exe"), null);
  // Every browser importable extension must reach the OS dialog filter and the
  // <input accept> list (accept is derived from the same array).
  const listed = [...mediaTs.matchAll(/^  "([a-z0-9]+)",$/gm)].map((m) => m[1]);
  assert.deepEqual(listed, supported);
  assert.match(mediaTs, /STUDIO_MEDIA_ACCEPT = `\$\{STUDIO_MEDIA_EXTENSIONS\.map/);
  for (const ext of ["m4a", "aac", "flac", "oga", "gif", "bmp"]) {
    assert.ok(studioRs.includes(`"${ext}"`), `Rust extension allowlist missing .${ext}`);
  }
  for (const mime of ["video/", "image/", "audio/"]) {
    assert.ok(mediaTs.includes(mime), `accept string missing ${mime}`);
  }
  assert.match(clipStudio, /data-studio-dropzone/);
  assert.match(clipStudio, /onDragOver=/);
  assert.match(clipStudio, /onDrop=\{\(e\) => void onMediaDrop\(e\)\}/);
  assert.match(clipStudio, /importBrowserFiles/);
  assert.match(clipStudio, /importFromPicker/);
  assert.match(clipStudio, /importNativePaths/);
  assert.match(clipStudio, /data-studio-import/);
  assert.match(clipStudio, /data-studio-asset=/);
});

test("E3: browser media import detects embedded audio tracks", () => {
  const fake = (value: Record<string, unknown>) => value as unknown as HTMLMediaElement;
  assert.equal(mediaElementHasAudio(fake({ mozHasAudio: true })), true);
  assert.equal(mediaElementHasAudio(fake({ mozHasAudio: false })), false);
  assert.equal(mediaElementHasAudio(fake({ audioTracks: { length: 1 } })), true);
  assert.equal(mediaElementHasAudio(fake({ audioTracks: { length: 0 } })), false);
  let stopped = 0;
  assert.equal(
    mediaElementHasAudio(
      fake({
        captureStream: () => ({
          getAudioTracks: () => [{}],
          getTracks: () => [{ stop: () => { stopped += 1; } }],
        }),
      }),
    ),
    true,
    "Chromium captureStream audio track means the video has audio",
  );
  assert.equal(
    mediaElementHasAudio(
      fake({
        captureStream: () => ({
          getAudioTracks: () => [],
          getTracks: () => [{ stop: () => { stopped += 1; } }],
        }),
      }),
    ),
    false,
    "video-only captureStream must not mark a silent video as audible",
  );
  assert.equal(stopped, 2, "capture stream tracks are released after probing");
  assert.equal(mediaElementHasAudio(fake({})), true, "unsupported hosts keep the conservative audio fallback");
  assert.ok(mediaTs.includes("hasAudio = meta.hasAudio"));
  assert.ok(mediaTs.includes('kind === "audio" ? true : mediaElementHasAudio(el)'));
});

test("E1: media-bin import rejects empty/corrupt/unsupported files per entry without dropping valid ones", () => {
  // Rust: structured per-file result instead of aborting the batch on the
  // first unusable path.
  assert.match(studioRs, /pub struct StudioMediaImportResult \{/);
  assert.match(studioRs, /pub struct StudioMediaRejection \{/);
  assert.match(studioRs, /pub enum StudioMediaRejectReason \{/);
  for (const variant of ["Missing", "NotAFile", "Unsupported", "Empty", "Unreadable"]) {
    assert.ok(studioRs.includes(variant), `missing reject reason ${variant}`);
  }
  assert.match(
    studioRs,
    /pub async fn studio_media_import\(paths: Vec<String>\) -> Result<StudioMediaImportResult>/,
  );
  const importStart = studioRs.indexOf(
    "async fn import_media_in(root: &Path, raw_paths: &[String]) -> Result<StudioMediaImportResult> {",
  );
  const importEnd = studioRs.indexOf("async fn resolve_asset_in(", importStart);
  assert.ok(importStart > 0 && importEnd > importStart, "import_media_in must return the structured result");
  const importBody = studioRs.slice(importStart, importEnd);
  assert.match(importBody, /metadata\.is_file\(\)/, "directories must be rejected");
  assert.match(importBody, /if metadata\.len\(\) == 0 \{[\s\S]*?StudioMediaRejectReason::Empty[\s\S]*?continue;/);
  assert.match(importBody, /StudioMediaRejectReason::Unsupported[\s\S]*?continue;/);
  assert.match(importBody, /StudioMediaRejectReason::Unreadable[\s\S]*?continue;/);
  assert.match(importBody, /StudioMediaRejectReason::Missing/);
  assert.match(importBody, /if !result\.assets\.is_empty\(\) \{[\s\S]*?save_registry/);
  assert.ok(
    studioRs.includes("async fn media_import_batch_skips_unusable_files_and_keeps_valid_ones()"),
    "missing Rust regression test for the mixed batch",
  );

  // TypeScript contract + mock core mirror the structured shape.
  const typesTs = source("src/studio/types.ts");
  assert.match(typesTs, /export interface StudioMediaImportResult \{/);
  assert.match(typesTs, /export interface StudioMediaRejection \{/);
  assert.match(
    typesTs,
    /export type StudioMediaRejectReason = "missing" \| "not-a-file" \| "unsupported" \| "empty" \| "unreadable";/,
  );
  assert.match(bindings, /studio_media_import\(paths: string\[\]\): Promise<StudioMediaImportResult>/);
  const mockStart = mock.indexOf("async studio_media_import(");
  const mockEnd = mock.indexOf("async studio_media_preview", mockStart);
  assert.ok(mockStart > 0 && mockEnd > mockStart);
  const mockBody = mock.slice(mockStart, mockEnd);
  assert.match(mockBody, /const result: StudioMediaImportResult = \{ assets: \[\], rejected: \[\] \};/);
  assert.match(mockBody, /assetKindForMime\(name\)/);
  assert.match(mockBody, /reason: "unsupported"/);
  assert.ok(!mockBody.includes(': "video";'), "the mock importer must not silently default unknown files to video");

  // Browser import: no fabricated metadata, explicit per-file rejects.
  assert.match(mediaTs, /export async function importBrowserFiles\(files: File\[\]\): Promise<StudioMediaImportResult>/);
  assert.match(mediaTs, /if \(file\.size === 0\) return rejectFile\(file, "empty"\);/);
  assert.match(mediaTs, /if \(!kind\) return rejectFile\(file, "unsupported"\);/);
  assert.match(mediaTs, /if \(!meta\.ok\) return unreadable\(\);/);
  assert.match(mediaTs, /URL\.revokeObjectURL\(url\)/);
  const elementProbe = mediaTs.slice(
    mediaTs.indexOf("function mediaElementMetadata("),
    mediaTs.indexOf("async function browserMediaChannels("),
  );
  assert.ok(!elementProbe.includes("1920"), "corrupt/0-byte probes must not fabricate 1920x1080");
  assert.ok(!elementProbe.includes("hasAudio: true"), "corrupt/0-byte probes must not fabricate hasAudio");
  const imageProbe = mediaTs.slice(
    mediaTs.indexOf("function imageMetadata("),
    mediaTs.indexOf("type BrowserImportEntry"),
  );
  assert.ok(!imageProbe.includes("1920"), "image probes must not fabricate 1920x1080");
  assert.match(mediaTs, /export async function importNativePaths\(paths: string\[\]\): Promise<StudioMediaImportResult>/);

  // UI: one shared applyImport reports skipped files instead of a fake success.
  assert.match(clipStudio, /const applyImport = useCallback\(/);
  assert.ok(
    (clipStudio.match(/applyImport\(/g) ?? []).length >= 4,
    "native drop, picker, drop and file input must all route through applyImport",
  );
  assert.match(clipStudio, /t\("studio\.importedSkippedFmt", \{ n: next\.length, skipped: rejected\.length \}\)/);
  assert.match(clipStudio, /t\("studio\.importRejectedFmt", \{ n: rejected\.length \}\), "error"/);
  assert.ok(!clipStudio.includes("addAssets"), "the old all-or-nothing addAssets path must be gone");

  const enFlat = flatten((en as Record<string, unknown>).studio, "studio");
  const koFlat = flatten((ko as Record<string, unknown>).studio, "studio");
  for (const key of ["studio.importedSkippedFmt", "studio.importRejectedFmt"]) {
    assert.ok(enFlat[key]?.trim(), `missing en ${key}`);
    assert.ok(koFlat[key]?.trim(), `missing ko ${key}`);
  }
});

test("E3: embedded preview video follows its paired audio clock during shuttle", () => {
  assert.ok(preview.includes("function pairedPreviewAudioElement(clipId: string): HTMLAudioElement | null"));
  assert.ok(preview.includes("audio[data-studio-audio=\"${escaped}\"]"));
  assert.ok(preview.includes("const pairedAudio = shouldPlay ? pairedPreviewAudioElement(clip.id) : null;"));
  assert.ok(preview.includes("pairedAudio && !pairedAudio.seeking && pairedAudio.readyState >= 2"));
  assert.ok(preview.includes("const timelineJump = isPreviewTimelineJump(lastVideoTarget.current.get(el) ?? null, target, now, signedMediaRate);"));
  assert.ok(preview.includes("previewVideoSyncDecision({"));
  assert.ok(preview.includes("const timelineJump = isPreviewTimelineJump(lastAudioTarget.current, target, now, signedMediaRate);"));
  assert.ok(preview.includes("previewAudioSyncDecision({"));

  // Normal 1x/4x playback advances target at wall-clock rate; consecutive ruler
  // clicks or backward scrubs are timeline jumps.
  assert.equal(previewSync.isPreviewTimelineJump({ target: 2, at: 1000 }, 2.016, 1016, 1), false);
  assert.equal(previewSync.isPreviewTimelineJump({ target: 2, at: 1000 }, 2.45, 1016, 1), true);
  assert.equal(previewSync.isPreviewTimelineJump({ target: 3.12, at: 1100 }, 2.45, 1116, 1), true);
  assert.equal(previewSync.isPreviewTimelineJump({ target: 2, at: 1000 }, 2, 1016, 1), false);
  assert.equal(previewSync.isPreviewTimelineJump({ target: 0, at: 1000 }, 0.4, 1200, 4), false);
  // Reverse 4x/16x moves at a negative signed rate; it must not look like a
  // new jump every frame, while a backward ruler click still does.
  assert.equal(previewSync.isPreviewTimelineJump({ target: 4, at: 1000 }, 3.935, 1016, -4), false);
  assert.equal(previewSync.isPreviewTimelineJump({ target: 16, at: 1000 }, 15.733, 1016, -16), false);
  assert.equal(previewSync.isPreviewTimelineJump({ target: 4, at: 1000 }, 2.0, 1016, -4), true);

  // The 720beed regression: 120 ms after the first ruler click, the second
  // click must override the in-flight 350 ms video cooldown and seek directly
  // to the new target instead of treating the seeking <audio> as its clock.
  const secondClick = previewSync.previewVideoSyncDecision({
    target: 3.12,
    audioTime: null,
    audioSeeking: true,
    currentTime: 2.45,
    seeking: true,
    mediaRate: 1,
    shouldPlay: true,
    reverse: false,
    timelineJump: true,
    msSinceLastSeek: 120,
  });
  assert.equal(secondClick.seek, true);
  assert.equal(secondClick.useAudioClock, false);
  assert.ok(Math.abs(secondClick.syncTarget - 3.12) < 1e-9);

  // After the audio seek completes, the free-running transport is ~0.13 s
  // ahead. Video follows the audio clock and nudges rate rather than seeking
  // again, so both elements converge instead of entering a seek spiral.
  const settled = previewSync.previewVideoSyncDecision({
    target: 3.25,
    audioTime: 3.12,
    audioSeeking: false,
    currentTime: 3.05,
    seeking: false,
    mediaRate: 1,
    shouldPlay: true,
    reverse: false,
    timelineJump: false,
    msSinceLastSeek: 130,
  });
  assert.equal(settled.seek, false);
  assert.equal(settled.useAudioClock, true);
  assert.ok(settled.playbackRate > 1 && settled.playbackRate <= 2);

  const audioAfterSeek = previewSync.previewAudioSyncDecision({
    target: 3.25,
    currentTime: 3.12,
    mediaRate: 1,
    shouldPlay: true,
    reverse: false,
    seeking: false,
    timelineJump: false,
  });
  assert.equal(audioAfterSeek.seek, false, "0.13 s seek lag must be rate-corrected, not re-seeked");
  assert.ok(audioAfterSeek.playbackRate > 1.5 && audioAfterSeek.playbackRate <= 2);

  const audioSlowSeek = previewSync.previewAudioSyncDecision({
    target: 3.48,
    currentTime: 3.12,
    mediaRate: 1,
    shouldPlay: true,
    reverse: false,
    seeking: false,
    timelineJump: false,
  });
  assert.equal(audioSlowSeek.seek, false, "a slow 0.36 s seek must be caught by rate, not restarted");
  assert.equal(audioSlowSeek.playbackRate, 2);

  const audioLost = previewSync.previewAudioSyncDecision({
    target: 4,
    currentTime: 3.12,
    mediaRate: 1,
    shouldPlay: true,
    reverse: false,
    seeking: false,
    timelineJump: false,
  });
  assert.equal(audioLost.seek, true, "a 0.88 s drift still needs an audio seek");

  // A passed 350 ms cooldown must not seek the video away from a valid audio
  // clock; a seek into a moving audio clock freezes currentTime and widens the
  // A/V gap. Only timeline jumps and >1 s gaps may seek while following audio.
  const following = previewSync.previewVideoSyncDecision({
    target: 3.25,
    audioTime: 3.12,
    audioSeeking: false,
    currentTime: 2.95,
    seeking: false,
    mediaRate: 1,
    shouldPlay: true,
    reverse: false,
    timelineJump: false,
    msSinceLastSeek: 1000,
  });
  assert.equal(following.useAudioClock, true);
  assert.equal(following.seek, false, "cooldown must not trigger a seek while the audio clock is valid");
  assert.ok(following.playbackRate > 1 && following.playbackRate <= 2);

  // While audio catches up after a slow seek, video must keep using the audio
  // clock even though the free-running target is >0.5 s ahead; otherwise it
  // would seek to the target and break A/V sync.
  const slowCatchup = previewSync.previewVideoSyncDecision({
    target: 3.66,
    audioTime: 3.12,
    audioSeeking: false,
    currentTime: 3.02,
    seeking: false,
    mediaRate: 1,
    shouldPlay: true,
    reverse: false,
    timelineJump: false,
    msSinceLastSeek: 600,
  });
  assert.equal(slowCatchup.useAudioClock, true);
  assert.equal(slowCatchup.seek, false);
  assert.ok(slowCatchup.playbackRate > 1 && slowCatchup.playbackRate <= 2);

  const audioDuringSeek = previewSync.previewAudioSyncDecision({
    target: 2.533,
    currentTime: 2.45,
    mediaRate: 1,
    shouldPlay: true,
    reverse: false,
    seeking: true,
    timelineJump: false,
  });
  assert.equal(audioDuringSeek.seek, false, "advancing target must not restart an in-flight audio seek");
  assert.equal(audioDuringSeek.playbackRate, 1);

  const audioJump = previewSync.previewAudioSyncDecision({
    target: 3.12,
    currentTime: 2.45,
    mediaRate: 1,
    shouldPlay: true,
    reverse: false,
    seeking: true,
    timelineJump: true,
  });
  assert.equal(audioJump.seek, true, "a new ruler click must replace an in-flight audio seek");

  // At 16x shuttle a 0.13 s seek spans ~2.1 s of source time, so the audio
  // clock tolerance scales with mediaRate instead of cutting over to target.
  const fastClock = previewSync.previewVideoSyncDecision({
    target: 16.2,
    audioTime: 15.5,
    audioSeeking: false,
    currentTime: 15.5,
    seeking: false,
    mediaRate: 16,
    shouldPlay: true,
    reverse: false,
    timelineJump: false,
    msSinceLastSeek: 400,
  });
  assert.equal(fastClock.useAudioClock, true);
  assert.equal(fastClock.seek, false);
});

test("E3: reverse shuttle coalesces seeks without losing timeline jumps", () => {
  assert.ok(preview.includes("const reverse = playing && playbackRate < 0;"));
  assert.ok(preview.includes("const signedMediaRate = reverse ? -mediaRate : mediaRate;"));
  assert.ok(preview.includes("onSeeked={(event) => syncVideo(event.currentTarget)}"));
  assert.ok(preview.includes("onSeeked={(event) => syncAudio(event.currentTarget)}"));

  // While a reverse-seek is in flight, the continuously advancing reverse
  // target must not cancel it. Otherwise Chromium never presents a frame.
  const reverseVideoSeeking = previewSync.previewVideoSyncDecision({
    target: 2.52,
    audioTime: null,
    audioSeeking: false,
    currentTime: 2.533,
    seeking: true,
    mediaRate: 2,
    shouldPlay: false,
    reverse: true,
    timelineJump: false,
    msSinceLastSeek: 16,
  });
  assert.equal(reverseVideoSeeking.seek, false, "reverse video must wait for its in-flight seek");
  assert.equal(reverseVideoSeeking.useAudioClock, false);

  const reverseVideoReady = previewSync.previewVideoSyncDecision({
    target: 2.5,
    audioTime: null,
    audioSeeking: false,
    currentTime: 2.533,
    seeking: false,
    mediaRate: 2,
    shouldPlay: false,
    reverse: true,
    timelineJump: false,
    msSinceLastSeek: 80,
  });
  assert.equal(reverseVideoReady.seek, true, "once the prior seek lands, seek to the latest reverse target");

  const reverseAudioSeeking = previewSync.previewAudioSyncDecision({
    target: 2.52,
    currentTime: 2.533,
    mediaRate: 2,
    shouldPlay: false,
    reverse: true,
    seeking: true,
    timelineJump: false,
  });
  assert.equal(reverseAudioSeeking.seek, false, "reverse audio must also coalesce seeks");
  assert.equal(reverseAudioSeeking.playbackRate, 2);

  const reverseAudioReady = previewSync.previewAudioSyncDecision({
    target: 2.5,
    currentTime: 2.533,
    mediaRate: 2,
    shouldPlay: false,
    reverse: true,
    seeking: false,
    timelineJump: false,
  });
  assert.equal(reverseAudioReady.seek, true);

  // A ruler click while reverse playback is active is still a jump and must
  // replace the in-flight seek immediately.
  const reverseJump = previewSync.previewVideoSyncDecision({
    target: 1.2,
    audioTime: null,
    audioSeeking: false,
    currentTime: 2.533,
    seeking: true,
    mediaRate: 4,
    shouldPlay: false,
    reverse: true,
    timelineJump: true,
    msSinceLastSeek: 16,
  });
  assert.equal(reverseJump.seek, true);
  assert.ok(Math.abs(reverseJump.syncTarget - 1.2) < 1e-9);

  // True paused frame stepping has no running transport; the newest step must
  // still replace a pending seek so rapid Next/Prev key presses are not lost.
  const pausedStep = previewSync.previewVideoSyncDecision({
    target: 0.033,
    audioTime: null,
    audioSeeking: false,
    currentTime: 0.017,
    seeking: true,
    mediaRate: 1,
    shouldPlay: false,
    reverse: false,
    timelineJump: false,
    msSinceLastSeek: 10,
  });
  assert.equal(pausedStep.seek, true, "paused frame step keeps overriding an in-flight seek");
});

test("E3: a seeking audio element is never used as the video sync clock", () => {
  // Mid-seek audio can report a stale/requested time near the target. The pure
  // policy must ignore it instead of steering the video toward stale data.
  const staleAudio = previewSync.previewVideoSyncDecision({
    target: 5,
    audioTime: 4.2,
    audioSeeking: true,
    currentTime: 5,
    seeking: false,
    mediaRate: 1,
    shouldPlay: true,
    reverse: false,
    timelineJump: false,
    msSinceLastSeek: 1000,
  });
  assert.equal(staleAudio.useAudioClock, false);
  assert.ok(Math.abs(staleAudio.syncTarget - 5) < 1e-9);
  assert.equal(staleAudio.seek, false, "stale seeking-audio time must not trigger a seek");

  // Once the seek settles, the same nearby time is a valid audio clock again.
  const settledAudio = previewSync.previewVideoSyncDecision({
    target: 5,
    audioTime: 4.2,
    audioSeeking: false,
    currentTime: 5,
    seeking: false,
    mediaRate: 1,
    shouldPlay: true,
    reverse: false,
    timelineJump: false,
    msSinceLastSeek: 1000,
  });
  assert.equal(settledAudio.useAudioClock, true);
  assert.ok(Math.abs(settledAudio.syncTarget - 4.2) < 1e-9);
});

test("standalone project management: new/blank, save/load/delete, autosave + recovery", () => {
  assert.match(clipStudio, /createBlankProject/);
  assert.match(clipStudio, /studio_project_list/);
  assert.match(clipStudio, /studio_project_save/);
  assert.match(clipStudio, /studio_project_load/);
  assert.match(clipStudio, /studio_project_delete/);
  assert.match(clipStudio, /studio_recovery_save/);
  assert.match(clipStudio, /studio_recovery_load/);
  assert.match(clipStudio, /studio_recovery_clear/);
  assert.match(clipStudio, /t\("studio\.recoveryTitle"\)/);
  assert.match(clipStudio, /t\("studio\.newProject"\)/);
  assert.match(clipStudio, /data-studio-projects/);
  assert.match(clipStudio, /autosave/);
  // Independent local export dialog, separate from the SNS publish flow.
  assert.match(clipStudio, /EXPORT_PRESETS/);
  assert.match(clipStudio, /presetToRenderRequest/);
  assert.match(clipStudio, /studio_render/);
  assert.match(clipStudio, /data-studio-export/);
});

test("Vegas feel + Movavi one-click controls are wired in the UI", () => {
  for (const needle of [
    "splitClipAt",
    "rippleDeleteClip",
    "snapTime",
    "addMarker",
    "data-studio-ripple",
  ]) {
    assert.ok(
      clipStudio.includes(needle) || timeline.includes(needle),
      `${needle} missing from Studio UI`,
    );
  }
  assert.match(clipStudio, /e\.key\.toLowerCase\(\) === "j"/);
  assert.match(clipStudio, /e\.key\.toLowerCase\(\) === "k"/);
  assert.match(clipStudio, /e\.key\.toLowerCase\(\) === "l"/);
  assert.match(clipStudio, /e\.key\.toLowerCase\(\) === "s"/);
  assert.match(clipStudio, /e\.key === "Delete" \|\| e\.key === "Backspace"/);
  assert.match(timeline, /<kbd>S<\/kbd>/);
  assert.match(timeline, /<kbd>J<\/kbd>/);
  assert.match(timeline, /virtualTrackWindow/);
  assert.match(timeline, /virtualClipWindow/);
  assert.match(timeline, /studioPeakCache/);
  assert.match(timeline, /studioFrameCache/);
  assert.match(preview, /previewScale: 1 \| 0\.5 \| 0\.25/);
  assert.match(preview, /visualClipsAt\(project, playhead\)/);
  assert.match(preview, /visiblePreviewClipsAt\(project, playhead, assets, assetUrls\)/);
  assert.match(preview, /objectFit: clip\.fit/);
  assert.match(preview, /--stage-ratio/);
  assert.match(studioCss, /\.studio-stage-scroll\s*\{[^}]*container-type:\s*size/s);
  assert.match(studioCss, /\.studio-preview-layer\.is-media \.studio-layer-media\s*\{[^}]*position:\s*absolute/s);
  assert.match(preview, /active clip range is decoded/i);
  assert.match(clipStudio, /data-studio-undo/);
  assert.match(clipStudio, /data-studio-redo/);
  assert.match(clipStudio, /lowSpec/);
  assert.match(clipStudio, /chooseProxyHeight/);
  assert.match(inspector, /chromaKey|chroma/);
});

/* ───────────────────────── E1: tracks, project, history ───────────────────────── */

test("E1: unlimited tracks — add/remove/reorder/lock/mute/solo for all five kinds", () => {
  let project = model.createBlankProject("E1");
  const initial = project.tracks.length;
  for (const kind of model.TRACK_KINDS) {
    project = model.addTrack(project, kind);
  }
  assert.equal(project.tracks.length, initial + model.TRACK_KINDS.length);
  // 50+ unlimited tracks.
  for (let i = 0; i < 50; i++) project = model.addTrack(project, "video");
  assert.ok(project.tracks.length >= 55, `expected 55+ tracks, got ${project.tracks.length}`);

  const track = project.tracks[10];
  project = model.updateTrack(project, track.id, { locked: true, muted: true, solo: true });
  const locked = project.tracks.find((t) => t.id === track.id)!;
  assert.deepEqual(
    { locked: locked.locked, muted: locked.muted, solo: locked.solo },
    { locked: true, muted: true, solo: true },
  );

  // reorder: moving up swaps with the neighbour and is non-mutating.
  const before = project;
  const target = project.tracks[4];
  const neighbour = project.tracks[3];
  const moved = model.moveTrack(project, target.id, -1);
  assert.equal(moved.tracks[3].id, target.id);
  assert.equal(moved.tracks[4].id, neighbour.id);
  assert.equal(before.tracks[3].id, neighbour.id, "source project was mutated");

  // locked tracks reject clip edits.
  const clip = model.blankClip({ id: "locked-clip", start: 0, duration: 2 });
  assert.equal(model.addClip(project, track.id, clip), project);
  // unlock -> add works
  const unlocked = model.updateTrack(project, track.id, { locked: false });
  const withClip = model.addClip(unlocked, track.id, clip);
  assert.ok(model.locateClip(withClip, "locked-clip"));

  const afterRemove = model.removeTrack(withClip, track.id);
  assert.equal(afterRemove.tracks.some((t) => t.id === track.id), false);
});

test("E1: non-destructive JSON save/restore round-trip + normalization", () => {
  const project = model.createProjectFromClip({
    id: "clip-1",
    path: "/media/demo.mp4",
    durationSec: 12,
    sizeBytes: 1234,
    events: [{ kind: "kill", offsetS: 2.5 }],
  });
  const stretched = model.addTrack(project, "overlay", "Extra");
  const json = JSON.stringify(stretched);
  const restored = model.normalizeProject(JSON.parse(json));
  assert.equal(restored.id, stretched.id);
  assert.equal(restored.tracks.length, stretched.tracks.length);
  assert.equal(restored.markers.length, 1);
  assert.equal(restored.assets.length, 1);
  // saving again from the restored copy is byte-identical (stable schema)
  assert.equal(JSON.stringify(model.normalizeProject(JSON.parse(JSON.stringify(restored)))), JSON.stringify(restored));
});

test("E1: .fmproj codec rejects corrupt/partial/future files and migrates legacy v0", () => {
  const project = model.createProjectFromClip({
    id: "fmproj-source",
    path: "/media/fmproj.mp4",
    durationSec: 8,
    sizeBytes: 2048,
  });
  const encoded = projectFile.encodeProjectFile(project);
  const envelope = JSON.parse(encoded) as {
    format: string;
    version: number;
    checksum: string;
    project: Record<string, unknown>;
  };
  assert.equal(projectFile.PROJECT_FILE_EXTENSION, ".fmproj");
  assert.equal(envelope.format, projectFile.PROJECT_FILE_FORMAT);
  assert.equal(envelope.version, projectFile.PROJECT_FILE_VERSION);
  assert.match(envelope.checksum, /^fnv1a32:[0-9a-f]{8}$/);

  const roundtrip = projectFile.decodeProjectFile(encoded);
  if (!roundtrip.ok) assert.fail(`roundtrip failed: ${roundtrip.code}: ${roundtrip.message}`);
  assert.equal(roundtrip.legacy, false);
  assert.equal(roundtrip.migrated, false);
  assert.equal(roundtrip.project.id, project.id);
  assert.equal(roundtrip.project.tracks.length, project.tracks.length);
  assert.equal(
    JSON.stringify(projectFile.decodeProjectFile(projectFile.encodeProjectFile(roundtrip.project))),
    JSON.stringify(roundtrip),
    "encoding stays stable after normalization",
  );

  // Truncated/partial writes must fail closed instead of loading half a project.
  const truncated = projectFile.decodeProjectFile(encoded.slice(0, Math.floor(encoded.length / 2)));
  assert.equal(truncated.ok, false);
  if (!truncated.ok) assert.equal(truncated.code, "malformed-json");
  const empty = projectFile.decodeProjectFile("  \n");
  assert.equal(empty.ok, false);
  if (!empty.ok) assert.equal(empty.code, "empty");
  const partialEnvelope = projectFile.decodeProjectValue({
    format: projectFile.PROJECT_FILE_FORMAT,
    version: projectFile.PROJECT_FILE_VERSION,
  });
  assert.equal(partialEnvelope.ok, false);
  if (!partialEnvelope.ok) assert.equal(partialEnvelope.code, "partial");
  const partialProject = projectFile.decodeProjectValue({
    format: projectFile.PROJECT_FILE_FORMAT,
    version: projectFile.PROJECT_FILE_VERSION,
    project: { version: 1, id: "partial" },
  });
  assert.equal(partialProject.ok, false);
  if (!partialProject.ok) assert.equal(partialProject.code, "partial");
  // A parseable payload edit must fail the envelope checksum.
  const tampered = JSON.parse(JSON.stringify(envelope)) as typeof envelope;
  (tampered.project.tracks as Array<{ clips: Array<{ id: string }> }>)[0].clips[0].id = "";
  const tamperedResult = projectFile.decodeProjectValue(tampered);
  assert.equal(tamperedResult.ok, false);
  if (!tamperedResult.ok) assert.equal(tamperedResult.code, "checksum-mismatch");

  // Checksum-less earlier v1 envelopes and reordered keys stay compatible.
  const noChecksum = JSON.parse(encoded) as Record<string, unknown>;
  delete noChecksum.checksum;
  const noChecksumResult = projectFile.decodeProjectValue(noChecksum);
  assert.ok(noChecksumResult.ok, "checksum-less v1 envelopes must remain readable");
  const reordered = {
    ...envelope,
    project: Object.fromEntries(Object.entries(envelope.project).reverse()),
  };
  const reorderedResult = projectFile.decodeProjectValue(reordered);
  assert.ok(reorderedResult.ok, "checksum canonicalizes object key order");

  // With the checksum removed, corrupt shape is still rejected explicitly.
  const shapeEnvelope = JSON.parse(encoded) as Record<string, unknown>;
  delete shapeEnvelope.checksum;
  const shapeProject = shapeEnvelope.project as {
    tracks: Array<{ clips: Array<{ id: string }> }>;
  };
  shapeProject.tracks[0].clips[0].id = "";
  const shapeResult = projectFile.decodeProjectValue(shapeEnvelope);
  assert.equal(shapeResult.ok, false);
  if (!shapeResult.ok) assert.equal(shapeResult.code, "invalid-project");

  // Legacy bare project JSON (v0, missing optional blocks) migrates forward.
  const legacyRaw = JSON.parse(JSON.stringify(project)) as Record<string, unknown>;
  legacyRaw.version = 0;
  delete legacyRaw.assets;
  delete legacyRaw.markers;
  const legacy = projectFile.decodeProjectValue(legacyRaw);
  if (!legacy.ok) assert.fail(`legacy decode failed: ${legacy.code}: ${legacy.message}`);
  assert.equal(legacy.legacy, true);
  assert.equal(legacy.migrated, true);
  assert.equal(legacy.project.version, model.PROJECT_VERSION);
  assert.deepEqual(legacy.project.assets, []);
  assert.deepEqual(legacy.project.markers, []);
  assert.equal(
    model.normalizeProject(JSON.parse(JSON.stringify(legacyRaw))).version,
    model.PROJECT_VERSION,
  );

  // A file from a newer build must be rejected, never silently downgraded.
  const futureEnvelope = projectFile.decodeProjectValue({
    ...envelope,
    version: projectFile.PROJECT_FILE_VERSION + 1,
  });
  assert.equal(futureEnvelope.ok, false);
  if (!futureEnvelope.ok) assert.equal(futureEnvelope.code, "future-version");
  const futureProject = projectFile.decodeProjectValue({
    ...project,
    version: model.PROJECT_VERSION + 1,
  });
  assert.equal(futureProject.ok, false);
  if (!futureProject.ok) assert.equal(futureProject.code, "future-version");
  assert.throws(
    () => projectFile.encodeProjectFile({ ...project, version: model.PROJECT_VERSION + 1 }),
    /future-version/,
  );

  // Recovery/load paths use the codec instead of accepting raw parsed JSON.
  assert.match(clipStudio, /pruneDeadDrafts\(readStudioDraftEntries\(\)\)/);
  assert.match(clipStudio, /pickRecoveryCandidate\(saved, drafts\)/);
  assert.match(clipStudio, /decodeProjectValue\(project\)/);
  assert.doesNotMatch(clipStudio, /saved\.version !== 1/);
  assert.match(mock, /encodeProjectFile\(project\)/);
  assert.match(mock, /decodeProjectFile\(raw\)/);
  assert.match(mock, /studio project store is corrupt/);
});

test("E1: legacy clip effect enums normalize to preview/Rust defaults", () => {
  // v0/legacy project JSON predates the universal effect fields. Rust's
  // serde defaults fill absent keys (Normal/Contain/None/false); the TS
  // loader must canonicalize the same values so the preview envelope never
  // reads `undefined` as an active effect.
  const LEGACY_EFFECT_KEYS = [
    "blend",
    "fit",
    "colorPreset",
    "transition",
    "transitionDuration",
    "backgroundBlur",
    "normalize",
    "ducking",
  ] as const;
  const makeProject = () => {
    let project = model.createBlankProject("legacy-effects");
    project.width = 640;
    project.height = 360;
    project.fps = 30;
    project.aspect = "16:9";
    project.autoCrossfade = false;
    const track = project.tracks.find((item) => item.kind === "video")!;
    project = model.addClip(project, track.id, model.blankClip({ id: "v1", start: 0, duration: 2 }));
    project = model.addClip(project, track.id, model.blankClip({ id: "v2", start: 2, duration: 2 }));
    return project;
  };
  const reference = makeProject();
  const referenceSiblings = reference.tracks[0].clips;
  const referenceClip = referenceSiblings.find((clip) => clip.id === "v1")!;

  const raw = JSON.parse(JSON.stringify(reference)) as {
    tracks: Array<{ clips: Array<Record<string, unknown>> }>;
  };
  for (const track of raw.tracks) {
    for (const clip of track.clips) {
      for (const key of LEGACY_EFFECT_KEYS) delete clip[key];
    }
  }
  const decoded = projectFile.decodeProjectValue(raw);
  if (!decoded.ok) assert.fail(`legacy decode failed: ${decoded.code}: ${decoded.message}`);
  const legacyTrack = decoded.project.tracks[0];
  const legacyClip = legacyTrack.clips.find((clip) => clip.id === "v1")!;
  assert.equal(legacyClip.blend, "normal");
  assert.equal(legacyClip.fit, "contain");
  assert.equal(legacyClip.colorPreset, "none");
  assert.equal(legacyClip.transition, "none");
  assert.equal(legacyClip.transitionDuration, 0.35);
  assert.equal(legacyClip.backgroundBlur, false);
  assert.equal(legacyClip.normalize, false);
  assert.equal(legacyClip.ducking, false);

  // A missing transition used to trip `clip.transition !== "none"`, adding a
  // 0.35 s fade-out to the preview opacity and audio gain of every non-final
  // clip while Rust `clip_fades()` (Transition::None) exported no fade.
  for (const time of [0, 0.4, 1.7, 1.8, 1.9, 1.9667]) {
    const expected = model.transitionAlpha(referenceClip, referenceSiblings, time);
    assert.equal(expected, 1, `reference clip must stay opaque at ${time}`);
    assert.equal(model.transitionAlpha(legacyClip, legacyTrack.clips, time), expected, `legacy alpha at ${time}`);
    assert.equal(model.transformAt(legacyClip, time, legacyTrack.clips).opacity, 1, `legacy opacity at ${time}`);
    assert.equal(model.clipAudioGain(legacyClip, time, false, 0, legacyTrack.clips), 1, `legacy gain at ${time}`);
  }

  // Unknown enum strings survive the shape check too. Rust serde rejects the
  // whole file (`unknown variant`), so a TS save/recovery of such a project
  // must clamp them to the same defaults instead of echoing them back.
  const invalidRaw = JSON.parse(JSON.stringify(reference)) as typeof raw;
  for (const track of invalidRaw.tracks) {
    for (const clip of track.clips) {
      clip.blend = "sparkle";
      clip.fit = "stretch";
      clip.colorPreset = "neon";
      clip.transition = "spin";
      clip.backgroundBlur = "yes";
      clip.normalize = 1;
      clip.ducking = "true";
    }
  }
  const invalid = projectFile.decodeProjectValue(invalidRaw);
  if (!invalid.ok) assert.fail(`invalid enum decode failed: ${invalid.code}: ${invalid.message}`);
  const invalidClip = invalid.project.tracks[0].clips.find((clip) => clip.id === "v1")!;
  assert.equal(invalidClip.blend, "normal");
  assert.equal(invalidClip.fit, "contain");
  assert.equal(invalidClip.colorPreset, "none");
  assert.equal(invalidClip.transition, "none");
  assert.equal(invalidClip.backgroundBlur, false);
  assert.equal(invalidClip.normalize, false);
  assert.equal(invalidClip.ducking, false);
  assert.equal(model.transitionAlpha(invalidClip, invalid.project.tracks[0].clips, 1.9), 1);

  // Save -> reload keeps the canonical values in the .fmproj envelope.
  const savedLegacy = projectFile.encodeProjectFile(decoded.project);
  assert.match(savedLegacy, /"transition": "none"/);
  assert.match(savedLegacy, /"fit": "contain"/);
  const reloaded = projectFile.decodeProjectFile(savedLegacy);
  if (!reloaded.ok) assert.fail(`legacy reload failed: ${reloaded.code}: ${reloaded.message}`);
  const reloadedClip = reloaded.project.tracks[0].clips.find((clip) => clip.id === "v1")!;
  assert.equal(reloadedClip.blend, "normal");
  assert.equal(reloadedClip.fit, "contain");
  assert.equal(reloadedClip.colorPreset, "none");
  assert.equal(reloadedClip.transition, "none");
  assert.equal(reloadedClip.backgroundBlur, false);
  assert.equal(reloadedClip.normalize, false);
  assert.equal(reloadedClip.ducking, false);
  const savedInvalid = projectFile.encodeProjectFile(invalid.project);
  for (const bad of ["sparkle", "stretch", "neon", "spin", '"backgroundBlur": "yes"', '"normalize": 1']) {
    assert.equal(savedInvalid.includes(bad), false, `saved project echoed ${bad}`);
  }

  // The same missing `fit` mis-culled lower tracks in the preview: a 16:9
  // mp4 on a 9:16 stage is contain-fitted (letterboxed), yet without `fit`
  // coversPreviewStage() fell through to the cover path and dropped the
  // track below it, while FFmpeg (StudioFit::Contain default) draws it.
  let layered = model.createBlankProject("legacy-fit-occlusion");
  layered.width = 640;
  layered.height = 360;
  layered.fps = 30;
  layered.aspect = "9:16";
  layered.autoCrossfade = false;
  const mp4: StudioAsset = {
    id: "asset-top-mp4", name: "top.mp4", kind: "video", path: "/media/top.mp4", url: "blob:top",
    durationSec: 4, width: 1920, height: 1080, fps: 30, hasAudio: false, sizeBytes: 1,
  };
  const still: StudioAsset = {
    id: "asset-lower-img", name: "lower.png", kind: "image", path: "/media/lower.png",
    durationSec: 4, width: 320, height: 320, fps: 0, hasAudio: false, sizeBytes: 1,
  };
  layered.assets = [mp4, still];
  const topTrack = layered.tracks[0];
  layered = model.addClip(layered, topTrack.id, model.blankClip({
    id: "clip-top", kind: "media", assetId: "asset-top-mp4", name: "top.mp4", start: 0, duration: 2, sourceSpan: 2, keyframes: [],
  }));
  layered = model.addTrack(layered, "video", "Lower");
  const lowerTrack = layered.tracks.find((track) => track.name === "Lower")!;
  layered = model.addClip(layered, lowerTrack.id, model.blankClip({
    id: "clip-lower", kind: "image", assetId: "asset-lower-img", name: "lower.png", start: 0, duration: 2, sourceSpan: 0, keyframes: [],
  }));
  const layeredAssets = Object.fromEntries(layered.assets.map((asset) => [asset.id, asset]));
  // Decoded projects drop transient asset.url handles; the preview resolves
  // them through the session URL map (StudioPreview's assetUrls argument).
  const previewUrls = { "asset-top-mp4": mp4.url! };
  assert.deepEqual(
    model.visiblePreviewClipsAt(layered, 1, layeredAssets, previewUrls).map((item) => item.clip.id),
    ["clip-lower", "clip-top"],
    "explicit contain keeps both layers",
  );
  const occludedRaw = JSON.parse(JSON.stringify(layered)) as typeof raw;
  for (const track of occludedRaw.tracks) {
    for (const clip of track.clips) delete clip.fit;
  }
  const occluded = projectFile.decodeProjectValue(occludedRaw);
  if (!occluded.ok) assert.fail(`occlusion decode failed: ${occluded.code}: ${occluded.message}`);
  assert.equal(occluded.project.tracks[0].clips[0].fit, "contain");
  const occludedAssets = Object.fromEntries(occluded.project.assets.map((asset) => [asset.id, asset]));
  assert.deepEqual(
    model.visiblePreviewClipsAt(occluded.project, 1, occludedAssets, previewUrls).map((item) => item.clip.id),
    ["clip-lower", "clip-top"],
    "a legacy clip without fit must stay contain-fitted and keep the lower track",
  );

  // Rust mirrors the same serde defaults for the missing-key legacy shape.
  const production = studioRs.slice(0, studioRs.indexOf("#[cfg(test)]"));
  assert.ok(production.includes("pub blend: StudioBlend,"));
  assert.ok(production.includes("pub fit: StudioFit,"));
  assert.ok(production.includes("pub transition: StudioTransition,"));
  assert.ok(production.includes("Self::Normal") && production.includes("Self::Contain"));
});

test("E1: native .fmproj persistence mirrors the TS envelope and keeps legacy JSON readable", () => {
  const production = studioRs.slice(0, studioRs.indexOf("#[cfg(test)]"));

  // Same envelope constants/format as the TypeScript codec.
  assert.ok(production.includes('const PROJECT_FILE_EXTENSION: &str = "fmproj";'));
  assert.ok(production.includes('const PROJECT_FILE_FORMAT: &str = "fullmoon-studio-project";'));
  assert.ok(production.includes("const PROJECT_FILE_VERSION: u32 = 1;"));

  // Native decode rejects empty/corrupt/partial/future/tampered files explicitly.
  assert.ok(
    production.includes(
      "fn decode_project_file(bytes: &[u8]) -> std::result::Result<StudioProject, ProjectFileError>",
    ),
  );
  assert.ok(production.includes("fn decode_project_value("));
  assert.ok(production.includes("fn encode_project_file(project: &StudioProject) -> Result<Vec<u8>>"));
  assert.ok(production.includes("ProjectFileError::Empty"));
  assert.ok(production.includes("ProjectFileError::MalformedJson"));
  assert.ok(production.includes("ProjectFileError::Partial("));
  assert.ok(production.includes("ProjectFileError::FutureVersion("));
  assert.ok(production.includes("ProjectFileError::ChecksumMismatch"));
  assert.ok(production.includes("ProjectFileError::UnsupportedFormat("));
  assert.ok(production.includes("fn project_file_checksum(project: &serde_json::Value) -> String"));
  assert.ok(production.includes('format!("fnv1a32:{hash:08x}")'));

  // Saves write `<id>.fmproj`; legacy `<id>.json` is only a read fallback.
  assert.ok(production.includes("fn project_file_path(root: &Path, id: &str) -> PathBuf"));
  assert.ok(production.includes("fn legacy_project_file_path(root: &Path, id: &str) -> PathBuf"));
  assert.ok(production.includes("let bytes = encode_project_file(&project)?;"));
  assert.ok(production.includes("let file = project_file_path(root, &project.id);"));
  assert.ok(production.includes("tokio::fs::read(project_file_path(root, &key)).await"));
  assert.ok(production.includes("tokio::fs::read(legacy_project_file_path(root, &key))"));
  assert.ok(production.includes("fmproj_stems"), "list skips legacy twins when .fmproj exists");
  assert.ok(production.includes("fn legacy_recovery_file(root: &Path) -> PathBuf"));
  assert.ok(
    production.includes("for file in [recovery_file(&root), legacy_recovery_file(&root)]"),
    "recovery clear must remove both the .fmproj slot and the legacy .json slot",
  );

  // Native roundtrip/corruption coverage exists in the Rust test module.
  const rustTests = studioRs.slice(studioRs.indexOf("#[cfg(test)]"));
  assert.ok(rustTests.includes("fn fmproj_codec_rejects_corrupt_partial_future_and_tampered_files()"));
  assert.ok(rustTests.includes("fn legacy_json_projects_and_recovery_still_load()"));
});

test("E1: recovery picks the newest valid .fmproj draft when core recovery is absent or corrupt", () => {
  const project = model.createProjectFromClip({
    id: "recovery-source",
    path: "/media/recovery.mp4",
    durationSec: 6,
    sizeBytes: 1024,
  });
  const oldAt = "2026-12-28T10:00:00.000Z";
  const newAt = "2026-12-29T10:00:00.000Z";
  const nowMs = Date.parse("2026-12-29T10:00:05.000Z");

  const older = projectFile.snapshotProjectForRecovery(project, oldAt);
  assert.equal(older.updatedAt, oldAt);
  assert.equal(older.version, model.PROJECT_VERSION);

  const newer = projectFile.snapshotProjectForRecovery(project, newAt);
  const newerRaw = projectFile.encodeProjectFile(newer);
  const olderRaw = projectFile.encodeProjectFile(older);

  // A valid newer draft wins over an older core recovery slot.
  const draftWins = projectFile.pickRecoveryCandidate(older, [
    { key: "pinion.studio.draft.other", raw: "{not-json" },
    { key: `pinion.studio.draft.${newer.id}`, raw: newerRaw },
  ], nowMs);
  if (!draftWins) assert.fail("expected a draft recovery candidate");
  assert.equal(draftWins.source, "draft");
  assert.equal(draftWins.draftKey, `pinion.studio.draft.${newer.id}`);
  assert.equal(draftWins.project.updatedAt, newAt);

  // With no usable core slot, a valid draft still recovers past corrupt data.
  const fallback = projectFile.pickRecoveryCandidate(
    { version: 1, id: "broken", tracks: "not-an-array" },
    [
      { key: "pinion.studio.draft.corrupt", raw: "{truncated" },
      { key: "pinion.studio.draft.valid", raw: olderRaw },
    ],
    nowMs,
  );
  if (!fallback) assert.fail("expected fallback to the valid draft");
  assert.equal(fallback.source, "draft");
  assert.equal(fallback.project.id, project.id);

  // Empty, stale, and future-version snapshots must not raise recovery.
  const empty = model.createBlankProject("empty");
  const emptyRaw = projectFile.encodeProjectFile(projectFile.snapshotProjectForRecovery(empty, newAt));
  const staleRaw = projectFile.encodeProjectFile(
    projectFile.snapshotProjectForRecovery(project, "2026-01-01T00:00:00.000Z"),
  );
  const futureRaw = JSON.stringify({
    format: projectFile.PROJECT_FILE_FORMAT,
    version: projectFile.PROJECT_FILE_VERSION,
    project: { ...project, version: model.PROJECT_VERSION + 1 },
  });
  const rejected = projectFile.pickRecoveryCandidate(null, [
    { key: "pinion.studio.draft.empty", raw: emptyRaw },
    { key: "pinion.studio.draft.stale", raw: staleRaw },
    { key: "pinion.studio.draft.future", raw: futureRaw },
  ], nowMs);
  assert.equal(rejected, null);

  // A core candidate wins a same-instant tie with a draft copy.
  const coreTie = projectFile.pickRecoveryCandidate(newer, [
    { key: `pinion.studio.draft.${newer.id}`, raw: newerRaw },
  ], nowMs);
  if (!coreTie) assert.fail("expected core tie candidate");
  assert.equal(coreTie.source, "core");

  assert.match(clipStudio, /pickRecoveryCandidate/);
  assert.match(clipStudio, /pinion\.studio\.draft\.\$\{snapshot\.id\}/);
  assert.match(clipStudio, /recovery\.draftKey/);
  assert.match(mock, /snapshotProjectForRecovery\(project\)/);
});

test("E1: switching or creating a project preserves a dirty recovery snapshot first", () => {
  const preserveStart = clipStudio.indexOf("const preserveDirtyProject = useCallback");
  const newStart = clipStudio.indexOf("const newBlankProject = useCallback");
  const loadStart = clipStudio.indexOf("const loadProject = useCallback");
  const recoverStart = clipStudio.indexOf("const recoverDraft = useCallback");
  assert.ok(
    preserveStart >= 0 && newStart > preserveStart && loadStart > newStart && recoverStart > loadStart,
    "project actions must define preserveDirtyProject before switching/loading",
  );
  const newSection = clipStudio.slice(newStart, loadStart);
  const loadSection = clipStudio.slice(loadStart, recoverStart);
  assert.match(newSection, /preserveDirtyProject\(\);/);
  assert.match(loadSection, /preserveDirtyProject\(\);/);
  assert.match(newSection, /replaceProject\(blank, false\)/);
  assert.match(loadSection, /replaceProject\(normalizeProject\(loaded\), false\)/);
  const preserveSection = clipStudio.slice(preserveStart, newStart);
  assert.match(preserveSection, /const current = projectRef\.current;/);
  assert.match(preserveSection, /if \(deletedProjectIdsRef\.current\.has\(current\.id\)\) return;/);
  assert.match(preserveSection, /const snapshot = writeRecoveryDraft\(current\);/);
});

test("E1: restored recovery stays dirty so autosave re-arms the recovery slots", () => {
  const recoverStart = clipStudio.indexOf("const recoverDraft = useCallback");
  const discardStart = clipStudio.indexOf("const discardRecovery = useCallback");
  assert.ok(recoverStart >= 0 && discardStart > recoverStart);
  const recoverSection = clipStudio.slice(recoverStart, discardStart);

  // Recovered work was never committed to the project store, yet accepting it
  // clears the core recovery slot and the local .fmproj draft. Marking the
  // document dirty is what lets autosave/unmount write the snapshot back.
  assert.match(recoverSection, /replaceProject\(normalizeProject\(recovery\.project\), true\)/);
  assert.doesNotMatch(recoverSection, /replaceProject\(normalizeProject\(recovery\.project\), false\)/);
  assert.match(recoverSection, /recoveryQueue\.clear\(\)/);

  // Both writers are gated on `dirty`, so a clean restored document would
  // never persist the recovered snapshot again.
  assert.match(
    clipStudio,
    /if \(isStressStudioFixture\(\) \|\| !dirty \|\| deletedProjectIdsRef\.current\.has\(project\.id\)\) return;\s*\n\s*const timer = window\.setTimeout/,
  );
  assert.match(
    clipStudio,
    /if \(isStressStudioFixture\(\) \|\| !dirtyRef\.current\) return;\s*\n\s*const current = projectRef\.current;\s*\n\s*if \(deletedProjectIdsRef\.current\.has\(current\.id\)\) return;\s*\n\s*const snapshot = writeRecoveryDraft\(current\);/,
  );
});

test("E1: window close flushes a dirty snapshot before the autosave debounce fires", () => {
  // React unmount cleanup never runs when the webview document is torn down,
  // so pagehide/beforeunload must flush the pending debounce window.
  assert.match(clipStudio, /window\.addEventListener\("pagehide", flush\)/);
  assert.match(clipStudio, /window\.addEventListener\("beforeunload", flush\)/);
  assert.match(clipStudio, /window\.removeEventListener\("pagehide", flush\)/);
  assert.match(clipStudio, /window\.removeEventListener\("beforeunload", flush\)/);

  const flushStart = clipStudio.indexOf("const flush = () => {");
  assert.ok(flushStart >= 0, "pagehide/beforeunload flush handler must be defined");
  const flushSection = clipStudio.slice(flushStart, flushStart + 500);
  assert.match(flushSection, /if \(isStressStudioFixture\(\) \|\| !dirtyRef\.current\) return;/);
  assert.match(flushSection, /const current = projectRef\.current;/);
  assert.match(flushSection, /if \(deletedProjectIdsRef\.current\.has\(current\.id\)\) return;/);
  assert.match(flushSection, /const snapshot = writeRecoveryDraft\(current\);/);
  assert.match(flushSection, /if \(snapshot\) void recoveryQueue\.save\(snapshot\)\.catch\(\(\) => \{\}\);/);
});

test("E1: autosave timestamp never leaks across projects or newer edits", () => {
  const mutateStart = clipStudio.indexOf("const mutate = useCallback");
  const replaceStart = clipStudio.indexOf("const replaceProject = useCallback");
  const seekStart = clipStudio.indexOf("const seek = useCallback");
  assert.ok(mutateStart >= 0 && replaceStart > mutateStart && seekStart > replaceStart);
  assert.match(
    clipStudio.slice(mutateStart, replaceStart),
    /setAutosaveAt\(null\)/,
    "a new edit must invalidate the previous autosave timestamp",
  );
  assert.match(
    clipStudio.slice(replaceStart, seekStart),
    /setAutosaveAt\(null\)/,
    "switching projects must drop the previous project's autosave timestamp",
  );

  // A queued core save from an earlier project (or a deleted project) must
  // not stamp the header.
  assert.match(
    clipStudio,
    /if \(!deletedProjectIdsRef\.current\.has\(snapshot\.id\) && projectRef\.current\.id === snapshot\.id\) \{\s*\n\s*setAutosaveAt\(new Date\(\)\);/,
  );
  // The label still distinguishes autosaved / unsaved / saved by `dirty`.
  assert.match(clipStudio, /dirty\s*\n\s*\? autosaveAt/);
});

test("E1: deleting a project forgets its local draft and matching recovery slot", () => {
  const deleteIndex = clipStudio.indexOf(".studio_project_delete(item.id)");
  assert.ok(deleteIndex >= 0, "project delete IPC must exist");
  const deleteSection = clipStudio.slice(deleteIndex, deleteIndex + 400);
  assert.match(deleteSection, /onDeleted\(item\.id\);/);
  assert.ok(
    deleteSection.indexOf("onDeleted(item.id)") < deleteSection.indexOf("studio.toastDeleted"),
    "draft/recovery cleanup must run after the store delete resolves",
  );
  assert.match(clipStudio, /onDeleted=\{forgetDeletedProject\}/);

  const forgetStart = clipStudio.indexOf("const forgetDeletedProject = useCallback");
  const discardStart = clipStudio.indexOf("const discardRecovery = useCallback");
  assert.ok(forgetStart >= 0 && discardStart > forgetStart, "forgetDeletedProject callback must exist");
  const forgetSection = clipStudio.slice(forgetStart, discardStart);
  assert.match(forgetSection, /localStorage\.removeItem\(`pinion\.studio\.draft\.\$\{id\}`\)/);
  // Wait for already-queued writes before reading the slot so a pending
  // autosave cannot land after the purge and recreate the slot.
  assert.match(
    forgetSection,
    /void recoveryQueue\s*\n\s*\.idle\(\)\s*\n\s*\.then\(\(\) => core\.studio_recovery_load\(\)\)/,
  );
  assert.match(forgetSection, /if \(slot && slot\.id === id\) return recoveryQueue\.clear\(\);/);
  assert.doesNotMatch(
    forgetSection,
    /core\.studio_recovery_clear\(/,
    "recovery clears must stay on the serialized queue",
  );
});

test("E1: project deletion requires an explicit confirmation", () => {
  // Deleting a saved project also purges its draft and matching recovery slot,
  // so the trash button on a project card must only arm a confirmation — never
  // call the destructive IPC on the first click.
  assert.equal((clipStudio.match(/\.studio_project_delete\(item\.id\)/g) ?? []).length, 1);
  assert.equal((clipStudio.match(/setPendingDeleteId\(item\.id\)/g) ?? []).length, 1);
  assert.match(clipStudio, /pendingDeleteId === item\.id/);

  const trashMarker = clipStudio.indexOf("data-studio-project-delete\n");
  assert.ok(trashMarker >= 0, "the project card must keep an explicit trash trigger marker");
  const trashBlock = clipStudio.slice(trashMarker - 220, trashMarker + 120);
  assert.match(trashBlock, /setPendingDeleteId\(item\.id\)/);
  assert.doesNotMatch(trashBlock, /studio_project_delete/);

  const confirmMarker = clipStudio.indexOf("data-studio-project-delete-confirm");
  assert.ok(confirmMarker >= 0, "the card must render an inline confirmation bar");
  const confirmBlock = clipStudio.slice(confirmMarker, confirmMarker + 1500);
  assert.match(confirmBlock, /t\("studio\.deleteConfirm"\)/);
  assert.match(confirmBlock, /t\("common\.cancel"\)/);
  assert.match(confirmBlock, /t\("common\.delete"\)/);
  assert.match(confirmBlock, /\.studio_project_delete\(item\.id\)/);
  assert.ok(
    confirmBlock.indexOf("onDeleted(item.id)") > confirmBlock.indexOf(".studio_project_delete(item.id)"),
    "draft/recovery cleanup must still run after the confirmed store delete resolves",
  );

  const cancelMarker = clipStudio.indexOf("data-studio-project-delete-cancel");
  assert.ok(cancelMarker >= 0);
  const cancelBlock = clipStudio.slice(cancelMarker - 240, cancelMarker + 80);
  assert.match(cancelBlock, /setPendingDeleteId\(null\)/);
  assert.doesNotMatch(cancelBlock, /studio_project_delete/);

  // Reopening the project dialog always starts with no pending destructive action.
  const openStart = clipStudio.indexOf("const [pendingDeleteId");
  const openReset = clipStudio.indexOf("setPendingDeleteId(null)", openStart);
  assert.ok(openReset > 0 && openReset < clipStudio.indexOf("void refresh();", openStart));
  assert.ok(studioCss.includes(".studio-project-delete-confirm"));
  assert.match(studioCss, /\.studio-project-card \{[^}]*flex-wrap: wrap/);
});

test("E1: deleting the currently open project detaches the editor and prevents resurrection", () => {
  const forgetStart = clipStudio.indexOf("const forgetDeletedProject = useCallback");
  const discardStart = clipStudio.indexOf("const discardRecovery = useCallback");
  assert.ok(forgetStart >= 0 && discardStart > forgetStart);
  const forgetSection = clipStudio.slice(forgetStart, discardStart);

  // Deleting the open project must detach the editor from the deleted id:
  // switch to a clean blank project and clear dirty/autosave synchronously for
  // unmount/pagehide/Save handlers that can run before the next render.
  assert.match(forgetSection, /deletedProjectIdsRef\.current\.add\(id\);/);
  assert.match(forgetSection, /if \(projectRef\.current\.id === id\) \{/);
  assert.match(forgetSection, /const blank = createBlankProject\(/);
  assert.match(forgetSection, /projectRef\.current = blank;/);
  assert.match(forgetSection, /dirtyRef\.current = false;/);
  assert.match(forgetSection, /replaceProject\(blank, false\);/);
  assert.ok(
    forgetSection.indexOf("dirtyRef.current = false") < forgetSection.indexOf("replaceProject(blank, false)"),
    "dirty must be cleared before the clean replacement render",
  );
  assert.match(
    forgetSection,
    /setRecovery\(\(current\) => \(current && current\.project\.id === id \? null : current\)\);/,
    "a recovery dialog offering the deleted project must be dismissed",
  );

  // Autosave debounce, unmount cleanup and pagehide/beforeunload flush must
  // all refuse to write the deleted id back into a draft or recovery slot.
  const autosaveStart = clipStudio.indexOf("/* autosave into both");
  const nativeDropStart = clipStudio.indexOf("/* native Tauri file drops");
  assert.ok(autosaveStart >= 0 && nativeDropStart > autosaveStart);
  const writers = clipStudio.slice(autosaveStart, nativeDropStart);
  assert.match(writers, /!dirty \|\| deletedProjectIdsRef\.current\.has\(project\.id\)/);
  assert.match(writers, /if \(deletedProjectIdsRef\.current\.has\(project\.id\)\) return;/);
  assert.match(writers, /!deletedProjectIdsRef\.current\.has\(snapshot\.id\)/);
  assert.equal(
    (writers.match(/if \(deletedProjectIdsRef\.current\.has\(current\.id\)\) return;/g) ?? []).length,
    2,
    "unmount cleanup and pagehide flush must both skip a deleted snapshot",
  );

  // Switching projects/new project must not preserve a deleted snapshot.
  const preserveStart = clipStudio.indexOf("const preserveDirtyProject = useCallback");
  const newStart = clipStudio.indexOf("const newBlankProject = useCallback");
  assert.ok(preserveStart >= 0 && newStart > preserveStart);
  assert.match(clipStudio.slice(preserveStart, newStart), /deletedProjectIdsRef\.current\.has\(current\.id\)/);

  // Manual save: a stale Save click is ignored, and an in-flight save that
  // raced the delete re-deletes the upserted id instead of claiming success.
  const saveStart = clipStudio.indexOf("const saveProject = useCallback");
  assert.ok(saveStart >= 0 && preserveStart > saveStart);
  const saveSection = clipStudio.slice(saveStart, preserveStart);
  assert.match(saveSection, /if \(deletedProjectIdsRef\.current\.has\(projectRef\.current\.id\)\) return;/);
  assert.match(saveSection, /if \(deletedProjectIdsRef\.current\.has\(saved\.id\)\) \{/);
  assert.match(saveSection, /core\.studio_project_delete\(saved\.id\)/);
  assert.ok(
    saveSection.indexOf("deletedProjectIdsRef.current.has(saved.id)") <
      saveSection.indexOf('notify(t("studio.toastSaved")'),
    "a deleted project must never report a successful save",
  );
});

test("E1: recovery probe prunes dead .fmproj drafts but keeps offerable ones", () => {
  const project = model.createProjectFromClip({
    id: "prune-source",
    path: "/media/prune.mp4",
    durationSec: 4,
    sizeBytes: 512,
  });
  const nowMs = Date.parse("2026-12-29T10:00:00.000Z");

  const fresh = projectFile.snapshotProjectForRecovery(project, "2026-12-28T10:00:00.000Z");
  const stale = projectFile.snapshotProjectForRecovery(project, "2026-12-20T10:00:00.000Z");
  const empty = projectFile.snapshotProjectForRecovery(
    model.createBlankProject("empty-prune"),
    "2026-12-28T10:00:00.000Z",
  );

  const entries = [
    { key: "pinion.studio.draft.fresh", raw: projectFile.encodeProjectFile(fresh) },
    { key: "pinion.studio.draft.stale", raw: projectFile.encodeProjectFile(stale) },
    { key: "pinion.studio.draft.empty", raw: projectFile.encodeProjectFile(empty) },
    { key: "pinion.studio.draft.corrupt", raw: "{truncated" },
    { key: "unrelated.key", raw: projectFile.encodeProjectFile(fresh) },
  ];
  const { live, deadKeys } = projectFile.pruneDeadDrafts(entries, nowMs);
  assert.deepEqual(live.map((entry) => entry.key), ["pinion.studio.draft.fresh"]);
  assert.deepEqual(deadKeys.sort(), [
    "pinion.studio.draft.corrupt",
    "pinion.studio.draft.empty",
    "pinion.studio.draft.stale",
  ]);

  // Pruned live entries are exactly the ones the probe would still offer.
  const candidate = projectFile.pickRecoveryCandidate(null, live, nowMs);
  assert.equal(candidate?.draftKey, "pinion.studio.draft.fresh");

  // The probe deletes the dead keys before picking a candidate.
  assert.match(clipStudio, /for \(const key of deadKeys\)/);
  assert.match(clipStudio, /localStorage\.removeItem\(key\)/);
  const pruneIndex = clipStudio.indexOf("pruneDeadDrafts(readStudioDraftEntries())");
  const pickIndex = clipStudio.indexOf("pickRecoveryCandidate(saved, drafts)");
  assert.ok(pruneIndex >= 0 && pickIndex > pruneIndex);
});

test("E1: recovery never offers a snapshot older than the saved project", () => {
  const project = model.createProjectFromClip({
    id: "stamp-source",
    path: "/media/stamp.mp4",
    durationSec: 5,
    sizeBytes: 640,
  });
  const nowMs = Date.parse("2026-12-29T10:00:00.000Z");
  const snapshotAt = "2026-12-28T10:00:00.000Z";
  const newerSave = "2026-12-28T10:05:00.000Z";
  const olderSave = "2026-12-28T09:55:00.000Z";
  const snapshot = projectFile.snapshotProjectForRecovery(project, snapshotAt);

  // The store already holds a newer revision (save completed, clear interrupted).
  assert.equal(
    projectFile.pickRecoveryCandidate(snapshot, [], nowMs, undefined, { [project.id]: newerSave }),
    null,
    "a snapshot older than the saved project must never be offered",
  );
  // Equal timestamps are superseded as well.
  assert.equal(
    projectFile.pickRecoveryCandidate(snapshot, [], nowMs, undefined, { [project.id]: snapshotAt }),
    null,
  );
  // A genuinely newer snapshot is still offered.
  const live = projectFile.pickRecoveryCandidate(snapshot, [], nowMs, undefined, { [project.id]: olderSave });
  assert.equal(live?.source, "core");
  assert.equal(live?.project.id, project.id);

  // A superseded top candidate must not hide another project's valid draft.
  const other = projectFile.snapshotProjectForRecovery(
    model.createProjectFromClip({
      id: "stamp-other",
      path: "/media/other.mp4",
      durationSec: 3,
      sizeBytes: 100,
    }),
    "2026-12-28T09:00:00.000Z",
  );
  const otherDraftKey = `pinion.studio.draft.${other.id}`;
  const fallback = projectFile.pickRecoveryCandidate(
    snapshot,
    [{ key: otherDraftKey, raw: projectFile.encodeProjectFile(other) }],
    nowMs,
    undefined,
    { [project.id]: newerSave },
  );
  assert.equal(fallback?.project.id, other.id);
  assert.equal(fallback?.draftKey, otherDraftKey);

  // The probe resolves saved stamps from the store and passes them through.
  assert.match(clipStudio, /const stamps: Record<string, string> = \{\};/);
  assert.match(
    clipStudio,
    /pickRecoveryCandidate\(saved, freshDrafts, Date\.now\(\), RECOVERY_MAX_AGE_MS, stamps\)/,
  );
  const listIndex = clipStudio.indexOf("studio_project_list()");
  assert.ok(
    listIndex > 0 && listIndex < clipStudio.indexOf("pickRecoveryCandidate(saved, freshDrafts, Date.now()"),
  );
});

test("E1: modal dialogs block editing shortcuts so Cmd+S cannot clear a pending recovery", () => {
  const keyStart = clipStudio.indexOf("const onKey = (e: KeyboardEvent) => {");
  assert.ok(keyStart >= 0, "global shortcut handler must exist");
  const keySection = clipStudio.slice(keyStart, keyStart + 1600);
  const gate = keySection.indexOf("if (recovery || projectsOpen || exportOpen) return;");
  const saveShortcut = keySection.indexOf('if (mod && e.key.toLowerCase() === "s") {');
  assert.ok(gate >= 0, "shortcuts must early-return while a modal dialog is open");
  assert.ok(saveShortcut > gate, "the modal gate must run before the Cmd+S save shortcut");
  assert.match(clipStudio, /\}, \[exportOpen, projectsOpen, recovery\]\);/);
});

test("E1: superseded drafts are pruned once the saved project is newer", () => {
  const project = model.createProjectFromClip({
    id: "supersede-source",
    path: "/media/supersede.mp4",
    durationSec: 5,
    sizeBytes: 700,
  });
  const nowMs = Date.parse("2026-12-29T10:00:00.000Z");
  const snapshot = projectFile.snapshotProjectForRecovery(project, "2026-12-28T10:00:00.000Z");
  const entry = {
    key: `pinion.studio.draft.${project.id}`,
    raw: projectFile.encodeProjectFile(snapshot),
  };

  const withoutStamps = projectFile.pruneDeadDrafts([entry], nowMs);
  assert.equal(withoutStamps.live.length, 1, "a fresh draft stays live without saved stamps");
  assert.deepEqual(withoutStamps.deadKeys, []);

  const superseded = projectFile.pruneDeadDrafts([entry], nowMs, undefined, {
    [project.id]: "2026-12-28T10:05:00.000Z",
  });
  assert.equal(superseded.live.length, 0);
  assert.deepEqual(superseded.deadKeys, [entry.key]);

  const newer = projectFile.pruneDeadDrafts([entry], nowMs, undefined, {
    [project.id]: "2026-12-28T09:55:00.000Z",
  });
  assert.equal(newer.live.length, 1, "a draft newer than the saved project must survive");

  // The probe re-prunes with saved stamps and removes superseded keys.
  assert.match(
    clipStudio,
    /pruneDeadDrafts\(\s*drafts,\s*Date\.now\(\),\s*RECOVERY_MAX_AGE_MS,\s*stamps,?\s*\)/,
  );
  assert.match(clipStudio, /for \(const key of supersededKeys\)/);
});

test("E1: discarding a recovery leaves other projects' drafts and core slots intact", () => {
  const discardStart = clipStudio.indexOf("const discardRecovery = useCallback");
  const undoStart = clipStudio.indexOf("const undo = useCallback");
  assert.ok(discardStart >= 0 && undoStart > discardStart);
  const section = clipStudio.slice(discardStart, undoStart);

  // Only the rejected candidate's draft keys are removed, never every draft.
  assert.match(section, /const projectId = recovery\.project\.id;/);
  assert.match(
    section,
    /for \(const key of \[recovery\.draftKey, `pinion\.studio\.draft\.\$\{projectId\}`\]\)/,
  );
  assert.doesNotMatch(section, /Object\.keys\(localStorage\)/);

  // The core slot is cleared only when it holds the rejected project.
  assert.match(section, /void core\s*\n\s*\.studio_recovery_load\(\)/);
  assert.match(
    section,
    /if \(slot && slot\.id === projectId\) return recoveryQueue\.clear\(\)\.then\(\(\) => null\);/,
  );
  assert.doesNotMatch(section, /core\.studio_recovery_clear\(/);

  // After discarding, the next valid candidate is offered immediately — but
  // only through the same saved-stamp gate the mount probe applies.
  assert.match(section, /const \{ live \} = pruneDeadDrafts\(readStudioDraftEntries\(\)\);/);
  assert.match(section, /const candidate = pickRecoveryCandidate\(slot, live\);/);
  assert.match(section, /if \(!candidate\) return;/);
  assert.match(section, /\.studio_project_list\(\)/);
  assert.match(section, /const stamps: Record<string, string> = \{\};/);
  assert.match(
    section,
    /pickRecoveryCandidate\(\s*slot,\s*freshDrafts,\s*Date\.now\(\),\s*RECOVERY_MAX_AGE_MS,\s*stamps,?\s*\)/,
  );
  assert.match(section, /\.catch\(\(\) => setRecovery\(candidate\)\);/);

  // Behaviour: a draft superseded by a newer saved revision is dropped from the
  // re-offer list, while another project's live draft is still offered.
  const nowMs = Date.parse("2026-12-29T10:00:00.000Z");
  const stale = projectFile.snapshotProjectForRecovery(
    model.createProjectFromClip({ id: "discard-stale", path: "/media/stale.mp4", durationSec: 3, sizeBytes: 10 }),
    "2026-12-28T09:00:00.000Z",
  );
  const fresh = projectFile.snapshotProjectForRecovery(
    model.createProjectFromClip({ id: "discard-live", path: "/media/live.mp4", durationSec: 3, sizeBytes: 10 }),
    "2026-12-28T10:00:00.000Z",
  );
  const entries = [
    { key: "pinion.studio.draft.discard-stale", raw: projectFile.encodeProjectFile(stale) },
    { key: "pinion.studio.draft.discard-live", raw: projectFile.encodeProjectFile(fresh) },
  ];
  const stamps = { [stale.id]: "2026-12-28T09:30:00.000Z" };
  const pruned = projectFile.pruneDeadDrafts(entries, nowMs, undefined, stamps);
  assert.deepEqual(pruned.deadKeys, ["pinion.studio.draft.discard-stale"]);
  const next = projectFile.pickRecoveryCandidate(null, pruned.live, nowMs, undefined, stamps);
  assert.equal(next?.project.id, fresh.id, "only the non-superseded project may be re-offered");
});

test("E1: an in-flight save never clears dirty or recovery for newer edits", () => {
  const saveStart = clipStudio.indexOf("const saveProject = useCallback");
  const preserveStart = clipStudio.indexOf("const preserveDirtyProject = useCallback");
  assert.ok(saveStart >= 0 && preserveStart > saveStart);
  const section = clipStudio.slice(saveStart, preserveStart);

  assert.match(section, /const startedAtRevision = revisionRef\.current;/);
  const guard = section.indexOf("if (revisionRef.current === startedAtRevision) {");
  const clear = section.indexOf("recoveryQueue.clear()");
  const dirtyFalse = section.indexOf("setDirty(false)");
  assert.ok(guard >= 0, "saveProject must compare the document revision after the IPC");
  assert.ok(clear > guard && dirtyFalse > guard, "recovery clear and dirty=false stay inside the guard");

  // Every document mutation bumps the revision synchronously.
  const mutateStart = clipStudio.indexOf("const mutate = useCallback");
  const replaceStart = clipStudio.indexOf("const replaceProject = useCallback");
  const seekStart = clipStudio.indexOf("const seek = useCallback");
  assert.match(clipStudio.slice(mutateStart, replaceStart), /revisionRef\.current \+= 1;/);
  assert.match(clipStudio.slice(replaceStart, seekStart), /revisionRef\.current \+= 1;/);

  const undoStart = clipStudio.indexOf("const undo = useCallback");
  const afterRedo = clipStudio.indexOf("/* media import + media-bin drops */");
  assert.ok(undoStart >= 0 && afterRedo > undoStart);
  const undoRedo = clipStudio.slice(undoStart, afterRedo);
  assert.equal((undoRedo.match(/revisionRef\.current \+= 1;/g) ?? []).length, 2, "undo and redo bump too");
});

test("E1: a failed project save reports a save error, not a media import error", () => {
  const saveStart = clipStudio.indexOf("const saveProject = useCallback");
  const preserveStart = clipStudio.indexOf("const preserveDirtyProject = useCallback");
  assert.ok(saveStart >= 0 && preserveStart > saveStart);
  const section = clipStudio.slice(saveStart, preserveStart);
  assert.match(section, /notify\(t\("studio\.saveError"\), "error"\)/);
  assert.ok(!section.includes("studio.importError"), "save failure must not reuse the media import error");

  // Media import paths still report the import error.
  assert.match(clipStudio, /notify\(t\("studio\.importError"\), "error"\)/);

  const enFlat = flatten((en as Record<string, unknown>).studio, "studio");
  const koFlat = flatten((ko as Record<string, unknown>).studio, "studio");
  assert.ok(enFlat["studio.saveError"]?.trim(), "missing en studio.saveError");
  assert.ok(koFlat["studio.saveError"]?.trim(), "missing ko studio.saveError");
  assert.notEqual(enFlat["studio.saveError"], enFlat["studio.importError"]);
  assert.notEqual(koFlat["studio.saveError"], koFlat["studio.importError"]);

  // Only the success branch clears dirty/recovery; a failed save keeps both.
  const failureIdx = section.indexOf('notify(t("studio.saveError"), "error")');
  assert.ok(failureIdx > 0);
  assert.ok(section.indexOf("setDirty(false)") > 0);
  assert.ok(section.indexOf("setDirty(false)") < failureIdx);
  assert.ok(section.indexOf("recoveryQueue.clear()") < failureIdx);
  assert.ok(!section.slice(failureIdx).includes("setDirty(false)"));
});

test("E1: native project list orders by parsed timestamp, not raw Rfc3339 text", () => {
  const production = studioRs.slice(0, studioRs.indexOf("#[cfg(test)]"));
  assert.ok(production.includes("fn timestamp_millis(value: &str) -> i64"));
  assert.ok(
    production.includes(
      "items.sort_by(|a, b| timestamp_millis(&b.updated_at).cmp(&timestamp_millis(&a.updated_at)));",
    ),
    "list_projects_in must sort by parsed instants",
  );
  assert.ok(!production.includes("b.updated_at.cmp(&a.updated_at)"));

  const rustTests = studioRs.slice(studioRs.indexOf("#[cfg(test)]"));
  assert.ok(rustTests.includes("fn project_list_orders_by_parsed_timestamp_not_raw_text()"));
});

test("E1: native save rejects future-version projects before writing a v1 envelope", () => {
  const production = studioRs.slice(0, studioRs.indexOf("#[cfg(test)]"));
  assert.ok(
    production.includes("fn ensure_supported_project_version(project: &StudioProject) -> Result<()>"),
  );
  assert.ok(production.includes("if project.version > PROJECT_FILE_VERSION {"));
  assert.equal(
    (production.match(/ensure_supported_project_version\(&project\)\?;/g) ?? []).length,
    2,
    "both project and recovery saves must reject future versions",
  );

  const rustTests = studioRs.slice(studioRs.indexOf("#[cfg(test)]"));
  assert.ok(rustTests.includes("fn future_version_projects_are_rejected_before_save()"));
});

test("E1: the ?studio=stress fixture never writes autosave drafts or recovery slots", () => {
  assert.match(clipStudio, /function isStressStudioFixture\(\): boolean \{/);
  assert.match(clipStudio, /if \(isStressStudioFixture\(\)\) return createStressProject\(64, 4\);/);
  assert.match(clipStudio, /if \(isStressStudioFixture\(\)\) return;/);

  // Autosave, unmount flush, pagehide flush and project-switch preserve all bail.
  assert.equal(
    (clipStudio.match(/isStressStudioFixture\(\) \|\| !dirty(?: \|\| deletedProjectIdsRef\.current\.has\(project\.id\))?\)/g) ?? []).length,
    1,
  );
  assert.equal(
    (clipStudio.match(/isStressStudioFixture\(\) \|\| !dirtyRef\.current\)/g) ?? []).length,
    3,
  );
  assert.equal(
    (clipStudio.match(/get\("studio"\) === "stress"/g) ?? []).length,
    1,
    "stress detection lives in one helper",
  );
});

test("E1: mock project list also orders by parsed timestamps", () => {
  assert.match(mock, /const at = Date\.parse\(a\.updatedAt\);/);
  assert.match(mock, /const bt = Date\.parse\(b\.updatedAt\);/);
  assert.match(mock, /if \(Number\.isFinite\(at\) && Number\.isFinite\(bt\)\) return bt - at;/);
  assert.doesNotMatch(mock, /\.sort\(\(a, b\) => b\.updatedAt\.localeCompare\(a\.updatedAt\)\);/);

  // The comparator ranks by instant even when raw strings sort the other way
  // ("...00.5Z" vs "...00.55Z") or carry an explicit UTC offset.
  const sort = (stamps: string[]) =>
    [...stamps].sort((a, b) => {
      const at = Date.parse(a);
      const bt = Date.parse(b);
      if (Number.isFinite(at) && Number.isFinite(bt)) return bt - at;
      return b.localeCompare(a);
    });
  const ordered = sort([
    "2026-12-29T09:00:00.5Z",
    "2026-12-29T09:00:00.55Z",
    "2026-12-29T18:00:01+09:00",
  ]);
  assert.deepEqual(ordered, [
    "2026-12-29T18:00:01+09:00",
    "2026-12-29T09:00:00.55Z",
    "2026-12-29T09:00:00.5Z",
  ]);
});

test("E1: persisted asset metadata is normalized and transient preview URLs are dropped", () => {
  const raw = model.createBlankProject("asset-normalize");
  raw.assets = [
    {
      id: "  asset-1  ",
      name: null as unknown as string,
      kind: "bogus" as unknown as StudioAsset["kind"],
      path: null as unknown as string,
      sourceClipId: null,
      url: "blob:http://localhost/dead-preview",
      durationSec: Number.NaN,
      width: Number.NaN,
      height: null as unknown as number,
      fps: Number.POSITIVE_INFINITY,
      hasAudio: null as unknown as boolean,
      channels: -1,
      sizeBytes: -10,
    } as unknown as StudioAsset,
  ];

  // JSON persistence turns NaN/Infinity into null; normalization must recover.
  const clean = model.normalizeProject(JSON.parse(JSON.stringify(raw)));
  const asset = clean.assets[0];
  assert.equal(asset.id, "asset-1");
  assert.equal(asset.name, "Asset");
  assert.equal(asset.kind, "video");
  assert.equal(asset.path, "");
  assert.equal(asset.durationSec, 0);
  assert.equal(asset.width, 0);
  assert.equal(asset.height, 0);
  assert.equal(asset.fps, 0);
  assert.equal(asset.hasAudio, false);
  assert.equal(asset.sizeBytes, 0);
  assert.equal(asset.channels, undefined);
  assert.equal(asset.url, "blob:http://localhost/dead-preview", "live session keeps its preview URL");
  const clip = model.mediaClipFromAsset(asset, "video");
  assert.equal(clip.name, "Asset");
  assert.ok(Number.isFinite(clip.duration) && Number.isFinite(clip.sourceSpan));

  const decoded = projectFile.decodeProjectFile(projectFile.encodeProjectFile(clean));
  if (!decoded.ok) assert.fail(`asset roundtrip failed: ${decoded.code}: ${decoded.message}`);
  assert.equal(decoded.project.assets[0].url, undefined, "persisted .fmproj must drop session blob URLs");
  assert.equal(decoded.project.assets[0].name, "Asset");
  assert.equal(
    JSON.stringify(model.normalizeProject(JSON.parse(JSON.stringify(clean)))),
    JSON.stringify(clean),
    "asset normalization must be idempotent",
  );
});

test("E1: recovery writes are serialized so an older autosave cannot overwrite a clear", async () => {
  const calls: string[] = [];
  const gates: Array<() => void> = [];
  const queue = createRecoveryQueue<number>(
    (snapshot) =>
      new Promise<void>((resolve, reject) => {
        calls.push(`save:${snapshot}:start`);
        gates.push(() => {
          if (snapshot === 1) {
            reject(new Error("quota"));
          } else {
            calls.push(`save:${snapshot}:end`);
            resolve();
          }
        });
      }),
    async () => {
      calls.push("clear");
    },
  );

  const first = queue.save(1);
  const second = queue.save(2);
  const cleared = queue.clear();
  for (let i = 0; i < 20 && gates.length < 1; i++) await Promise.resolve();
  assert.equal(gates.length, 1, "the first recovery write must start immediately");
  assert.deepEqual(calls, ["save:1:start"], "later writes must wait for the in-flight save");
  gates[0]();
  await assert.rejects(first, /quota/);
  for (let i = 0; i < 20 && gates.length < 2; i++) await Promise.resolve();
  assert.equal(gates.length, 2, "a failed save must not block the queued save");
  gates[1]();
  await second;
  await cleared;
  assert.deepEqual(calls, ["save:1:start", "save:2:start", "save:2:end", "clear"]);
  await queue.idle();

  // Every editor recovery mutation goes through the serialized queue adapter.
  assert.match(clipStudio, /createRecoveryQueue/);
  assert.match(clipStudio, /recoveryQueue\.save\(snapshot\)/);
  assert.match(clipStudio, /recoveryQueue\.clear\(\)/);
  assert.equal((clipStudio.match(/core\.studio_recovery_save\(/g) ?? []).length, 1);
  assert.equal((clipStudio.match(/core\.studio_recovery_clear\(/g) ?? []).length, 1);
});

test("E1: missing or non-finite imported clip durations fall back to safe asset metadata", () => {
  let index = 0;
  for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY, null]) {
    const project = model.createProjectFromClip({
      id: `import-boundary-${index}`,
      path: `/media/import-boundary-${index}.mp4`,
      durationSec: bad,
    });
    const asset = project.assets[0];
    assert.equal(asset.durationSec, 30, "invalid source duration must use the metadata fallback");
    assert.ok(Number.isFinite(asset.durationSec));
    const clip = model.locateClip(project, `clip-import-boundary-${index}`)!.clip;
    assert.ok(Number.isFinite(clip.duration) && clip.duration > 0);
    assert.ok(Number.isFinite(clip.sourceSpan) && clip.sourceSpan > 0);
    index++;
  }

  // Finite source durations keep their value above the minimum clip floor.
  assert.equal(
    model.createProjectFromClip({ id: "short", path: "/short.mp4", durationSec: 0.1 }).assets[0].durationSec,
    0.5,
  );
  assert.equal(
    model.createProjectFromClip({ id: "exact", path: "/exact.mp4", durationSec: 12.5 }).assets[0].durationSec,
    12.5,
  );
});

test("E1: non-finite source ranges are normalized before they can poison edits", () => {
  const raw = model.createBlankProject("source-range");
  raw.tracks[0].clips.push({
    ...model.blankClip({ id: "range", start: 2, duration: 5, speed: 1, freeze: 0 }),
    kind: "media",
    sourceStart: Number.NaN,
    sourceSpan: Number.POSITIVE_INFINITY,
  });
  // JSON save turns NaN/Infinity into null; normalization must recover both.
  const clean = model.normalizeProject(JSON.parse(JSON.stringify(raw)));
  let clip = model.locateClip(clean, "range")!.clip;
  assert.equal(clip.sourceStart, 0);
  assert.ok(Math.abs(clip.sourceSpan - 5) < 1e-6, "invalid span must recover to the playable duration");

  // Runtime non-finite input gets the same guard when a clip is added.
  const base = model.createBlankProject("source-range-add");
  const added = model.addClip(base, base.tracks[0].id, {
    ...model.blankClip({ id: "range2", start: 0, duration: 3 }),
    kind: "media",
    sourceStart: Number.NEGATIVE_INFINITY,
    sourceSpan: Number.NaN,
  });
  clip = model.locateClip(added, "range2")!.clip;
  assert.equal(clip.sourceStart, 0);
  assert.ok(Math.abs(clip.sourceSpan - 3) < 1e-6);

  // Downstream trim must stay finite instead of propagating the corrupt range.
  const trimmed = model.trimClip(clean, "range", "start", 3);
  clip = model.locateClip(trimmed, "range")!.clip;
  assert.equal(clip.start, 3);
  assert.ok(Number.isFinite(clip.sourceStart) && Number.isFinite(clip.sourceSpan));
});

test("E1: persisted keyframes are sanitized, clamped and sorted before transform use", () => {
  const raw = model.createBlankProject("kf-normalize");
  const clip = model.blankClip({ id: "kf-corrupt", start: 2, duration: 4, posX: 0.25, scale: 1 });
  clip.keyframes = [
    { ...model.makeKeyframe(1, { posX: 0.1 }), id: "early" },
    { ...model.makeKeyframe(99, { scale: 9, posX: -9, opacity: 2, rotation: 999 }), id: "late" },
    { ...model.makeKeyframe(2), id: "bad-at", at: null as unknown as number },
    { ...model.makeKeyframe(3, { scale: Number.NaN }), id: "bad-scale" },
    null as unknown as (typeof clip.keyframes)[number],
  ];
  raw.tracks[0].clips.push(clip);

  // JSON turns NaN into null; normalization must handle both persisted forms.
  const clean = model.normalizeProject(JSON.parse(JSON.stringify(raw)));
  const stored = model.locateClip(clean, "kf-corrupt")!;
  const keyframes = stored.clip.keyframes;
  assert.deepEqual(keyframes.map((k) => k.at), [1, 3, 4], "keyframes must be finite, clamped and sorted");
  assert.deepEqual(keyframes.map((k) => k.id), ["early", "bad-scale", "late"]);
  assert.equal(keyframes[1].scale, 1, "invalid transform falls back to the clip base");
  assert.equal(keyframes[2].scale, 4);
  assert.equal(keyframes[2].posX, -2);
  assert.equal(keyframes[2].opacity, 1);
  assert.equal(keyframes[2].rotation, 180);
  const tr = model.transformAt(stored.clip, 2, stored.track.clips);
  assert.ok(Object.values(tr).every((value) => Number.isFinite(value)));
});

test("E3: editor enforces the exporter's 256-keyframe limit in preview and Inspector", () => {
  const MAX_KEYFRAMES = 256;
  assert.equal(model.MAX_KEYFRAMES_PER_CLIP, MAX_KEYFRAMES, "TS cap must match Rust normalize_project()");

  // 256 linear opacity=1 keyframes over 0..0.6 s plus a 257th opacity=0 at
  // 1.0 s, intentionally supplied in reverse order. Normalization must sort
  // and dedupe first, then keep the 256 earliest chronological keyframes so
  // the editor previews the same curve the FFmpeg expression builder exports.
  const baseFrames = Array.from({ length: MAX_KEYFRAMES }, (_, index) => ({
    ...model.makeKeyframe((index * 0.6) / (MAX_KEYFRAMES - 1), { opacity: 1 }),
    id: `kf-${String(index).padStart(3, "0")}`,
    easing: "linear" as const,
  }));
  const tail = { ...model.makeKeyframe(1, { opacity: 0 }), id: "kf-tail-over-cap", easing: "linear" as const };
  let raw = model.createBlankProject("kf-limit");
  raw.width = 640;
  raw.height = 360;
  raw.fps = 30;
  const videoTrack = raw.tracks.find((track) => track.kind === "video")!;
  videoTrack.clips = [
    model.blankClip({
      id: "limit-clip",
      kind: "image",
      start: 0,
      duration: 1,
      volume: 0,
      opacity: 1,
      keyframes: [tail, ...baseFrames].reverse(),
    }),
  ];
  const clean = model.normalizeProject(raw);
  const clip = model.locateClip(clean, "limit-clip")!.clip;
  assert.equal(clip.keyframes.length, MAX_KEYFRAMES, "normalizeProject must cap persisted keyframes");
  assert.ok(!clip.keyframes.some((keyframe) => keyframe.id === "kf-tail-over-cap"), "the 257th chronological keyframe is dropped");
  assert.equal(clip.keyframes[0].at, 0);
  assert.ok(clip.keyframes[MAX_KEYFRAMES - 1].at <= 0.600001, "sorting must happen before truncation");
  assert.deepEqual(
    clip.keyframes.map((keyframe) => keyframe.at),
    [...clip.keyframes.map((keyframe) => keyframe.at)].sort((a, b) => a - b),
    "the kept keyframes stay chronologically sorted",
  );
  assert.equal(model.transformAt(clip, 0.9).opacity, 1, "preview holds the capped curve instead of fading to zero");

  // The Inspector's onAddKeyframe path must reject a 257th keyframe without
  // creating an undo step or dirtying the project.
  const atCap = structuredClone(clean);
  const attempted = model.addKeyframeAt(atCap, "limit-clip", 0.8);
  assert.equal(attempted.keyframeId, null, "addKeyframeAt must refuse a new keyframe at the cap");
  assert.equal(attempted.project, atCap, "a refused add returns the original project object");
  assert.equal(model.locateClip(attempted.project, "limit-clip")!.clip.keyframes.length, MAX_KEYFRAMES);
  // Re-selecting an existing timestamp still returns its id, and freeing a
  // slot by removing an interior keyframe allows one new keyframe.
  const existingAtCap = model.addKeyframeAt(atCap, "limit-clip", baseFrames[MAX_KEYFRAMES - 1].at);
  assert.ok(existingAtCap.project === atCap && existingAtCap.keyframeId, "an existing timestamp is not a new keyframe");
  const freed = model.removeKeyframe(atCap, "limit-clip", existingAtCap.keyframeId!);
  const readded = model.addKeyframeAt(freed, "limit-clip", 0.8);
  assert.ok(readded.keyframeId, "adding must work again after a slot is freed");
  assert.equal(model.locateClip(readded.project, "limit-clip")!.clip.keyframes.length, MAX_KEYFRAMES);

  // Inspector disables the Add button at the cap instead of calling a no-op
  // button and then hiding the hint behind an otherwise enabled control.
  assert.match(inspector, /MAX_KEYFRAMES_PER_CLIP/);
  assert.ok(
    inspector.includes("disabled={clip.keyframes.length >= MAX_KEYFRAMES_PER_CLIP}"),
    "Inspector Add keyframe button must disable at the cap",
  );
  assert.ok(
    inspector.includes('t("studio.keyframeLimitReached")'),
    "Inspector must explain why adding is disabled at the cap",
  );
  assert.ok(en["studio"].keyframeLimitReached?.trim(), "missing en studio.keyframeLimitReached");
  assert.ok(ko["studio"].keyframeLimitReached?.trim(), "missing ko studio.keyframeLimitReached");
  assert.ok(en["studio"].keyframeLimitHint?.trim(), "missing en studio.keyframeLimitHint");
  assert.ok(ko["studio"].keyframeLimitHint?.trim(), "missing ko studio.keyframeLimitHint");

  // Rust must apply the cap after clamp/sort/dedupe, matching TS normalization.
  assert.ok(studioRs.includes("const MAX_KEYFRAMES_PER_CLIP: usize = 256;"));
  const normalizeStart = studioRs.indexOf("fn normalize_project(");
  const normalizeEnd = studioRs.indexOf("fn project_summary(", normalizeStart);
  assert.ok(normalizeStart >= 0 && normalizeEnd > normalizeStart, "normalize_project() section missing");
  const normalizeBody = studioRs.slice(normalizeStart, normalizeEnd);
  assert.ok(!normalizeBody.includes("clip.keyframes.truncate(256);"), "legacy pre-sort truncate must be gone");
  const dedupeIdx = normalizeBody.indexOf("clip.keyframes = deduped_keyframes;");
  const capIdx = normalizeBody.indexOf("clip.keyframes.truncate(MAX_KEYFRAMES_PER_CLIP);");
  assert.ok(dedupeIdx >= 0, "normalize_project dedupe marker missing");
  assert.ok(capIdx > dedupeIdx, "Rust cap must run after sorting and dedupe");
});

test("E1: persisted text and sticker metadata are normalized before preview", () => {
  let raw = model.createBlankProject("graphic-normalize");
  raw = model.addTrack(raw, "text");
  raw = model.addTrack(raw, "sticker");
  const textTrack = raw.tracks.find((track) => track.kind === "text")!;
  const stickerTrack = raw.tracks.find((track) => track.kind === "sticker")!;

  // JSON turns NaN/Infinity into null; hand-edited or older projects can also
  // omit the whole text block. Both used to reach wrapCaptionText()/baseHex().
  const brokenText = model.blankClip({
    id: "broken-text",
    kind: "text",
    start: 0,
    duration: 3,
    text: {
      content: null as unknown as string,
      fontSize: Number.NaN,
      color: null as unknown as string,
      background: "not-a-color",
      bold: null as unknown as boolean,
      align: "diagonal" as unknown as "center",
    },
  });
  const missingText = model.blankClip({ id: "missing-text", kind: "text", start: 4, duration: 2 });
  delete (missingText as unknown as Record<string, unknown>).text;
  const validText = model.makeTextClip(0, "Hello", 2);
  textTrack.clips.push(brokenText, missingText, validText);
  stickerTrack.clips.push(
    model.blankClip({
      id: "broken-sticker",
      kind: "sticker",
      start: 0,
      duration: 2,
      sticker: { glyph: "", size: Number.POSITIVE_INFINITY, color: "#abc", background: "not-a-color" },
    }),
  );

  const clean = model.normalizeProject(JSON.parse(JSON.stringify(raw)));
  const defaults = {
    content: "Text",
    fontSize: 42,
    color: "#FFFFFF",
    background: "#0B101FE0",
    bold: true,
    align: "center",
  };
  for (const id of ["broken-text", "missing-text"]) {
    const text = model.locateClip(clean, id)!.clip;
    assert.deepEqual(text.text, defaults);
    assert.equal(model.wrapCaptionText(text.text!.content, text.text!.fontSize), "Text");
  }
  const kept = model.locateClip(clean, validText.id)!.clip;
  assert.deepEqual(kept.text, validText.text, "valid caption metadata must survive unchanged");
  const sticker = model.locateClip(clean, "broken-sticker")!.clip;
  assert.deepEqual(sticker.sticker, {
    glyph: "★",
    size: 148,
    color: "#AABBCC",
    background: "#0B101F99",
  });
  assert.equal(
    JSON.stringify(model.normalizeProject(JSON.parse(JSON.stringify(clean)))),
    JSON.stringify(clean),
    "graphic normalization must be idempotent",
  );
});

test("E1: bounded Undo/Redo history with future reset", () => {
  const base = model.createBlankProject("history");
  let history = model.createHistory(base, 3);
  const a = model.addTrack(history.present, "video");
  const b = model.addTrack(a, "text");
  const c = model.addTrack(b, "audio");
  const d = model.addTrack(c, "sticker");
  history = model.commitHistory(history, a);
  history = model.commitHistory(history, b);
  history = model.commitHistory(history, c);
  history = model.commitHistory(history, d);
  assert.equal(history.past.length, 3, "history must stay bounded");
  assert.equal(history.present.tracks.length, d.tracks.length);
  assert.deepEqual(model.historyFlags(history), { canUndo: true, canRedo: false });

  history = model.undoHistory(history);
  assert.notEqual(history.present, d);
  assert.deepEqual(model.historyFlags(history), { canUndo: true, canRedo: true });
  const undone = history;
  history = model.redoHistory(history);
  assert.equal(history.present, d);
  assert.equal(history.past.length, 3);

  // a new commit after undo drops the redo future
  const branch = model.commitHistory(undone, model.addTrack(undone.present, "overlay"));
  assert.deepEqual(model.historyFlags(branch), { canUndo: true, canRedo: false });
});

test("E1: no-op keyframe/speed/chroma/ducking edits leave no undo step or dirty flag", () => {
  let project = model.createBlankProject("noop-effects");
  const videoTrack = project.tracks[0].id;
  const audioTrack = project.tracks[1].id;
  project = model.addClip(project, videoTrack, model.blankClip({ id: "v", start: 0, duration: 4, sourceSpan: 4 }));
  project = model.addClip(project, audioTrack, {
    ...model.blankClip({ id: "aud", start: 0, duration: 4 }),
    kind: "audio",
    assetId: "asset-a",
    ducking: false,
  });

  // Speed: re-clicking the active preset is not an edit, and 1x -> 2x -> 4x
  // keeps the same source span instead of compounding the division.
  const speed2 = model.applyOneClickEffect(project, "v", { type: "speed", speed: 2 });
  assert.notEqual(speed2, project);
  assert.equal(model.locateClip(speed2, "v")!.clip.duration, 2);
  assert.equal(model.applyOneClickEffect(speed2, "v", { type: "speed", speed: 2 }), speed2);
  const speed4 = model.applyOneClickEffect(speed2, "v", { type: "speed", speed: 4 });
  assert.equal(model.locateClip(speed4, "v")!.clip.duration, 1, "2x -> 4x must halve once, not twice");
  assert.equal(model.applyOneClickEffect(speed4, "v", { type: "freeze", seconds: 0 }), speed4);

  // Chroma key: sending the value the clip already holds must not commit.
  const chromaOn = model.applyOneClickEffect(speed4, "v", { type: "chroma", enabled: true });
  assert.notEqual(chromaOn, speed4);
  assert.equal(model.applyOneClickEffect(chromaOn, "v", { type: "chroma", enabled: true }), chromaOn);
  const chroma = model.locateClip(chromaOn, "v")!.clip.chromaKey;
  assert.equal(model.updateClip(chromaOn, "v", { chromaKey: { ...chroma } }), chromaOn);

  // Audio ducking: toggling to the value it already holds is not an edit.
  const ducked = model.applyOneClickEffect(chromaOn, "aud", { type: "ducking", enabled: true });
  assert.notEqual(ducked, chromaOn);
  assert.equal(model.applyOneClickEffect(ducked, "aud", { type: "ducking", enabled: true }), ducked);

  // Keyframes: the same value again and a missing keyframe id are no-ops too.
  const added = model.addKeyframeAt(ducked, "v", 0.5);
  assert.ok(added.keyframeId, "a fresh keyframe must report its id");
  const scaled = model.updateKeyframe(added.project, "v", added.keyframeId!, { scale: 1.5 });
  assert.notEqual(scaled, added.project);
  assert.equal(model.updateKeyframe(scaled, "v", added.keyframeId!, { scale: 1.5 }), scaled);
  assert.equal(model.removeKeyframe(scaled, "v", "missing-keyframe"), scaled);

  // Real edits still walk the history one step at a time, both ways.
  let history = model.createHistory(project);
  for (const next of [speed2, speed4, chromaOn, ducked, added.project, scaled]) {
    history = model.commitHistory(history, next);
  }
  assert.equal(history.past.length, 6, "only real edits may enter the undo stack");
  for (let i = 0; i < 6; i++) history = model.undoHistory(history);
  assert.equal(history.present, project, "undo walks back to the untouched project");
  assert.equal(model.historyFlags(history).canUndo, false);
  for (let i = 0; i < 6; i++) history = model.redoHistory(history);
  assert.equal(history.present, scaled);

  // The screen layer never churns history/dirty for an identity return or an
  // undo/redo that sits on the stack boundary.
  assert.match(clipStudio, /if \(typeof updater !== "function" && updater === projectRef\.current\) return;/);
  const undoStart = clipStudio.indexOf("const undo = useCallback");
  const afterRedo = clipStudio.indexOf("/* media import + media-bin drops */");
  assert.ok(undoStart >= 0 && afterRedo > undoStart);
  const undoRedo = clipStudio.slice(undoStart, afterRedo);
  assert.match(undoRedo, /if \(!historyFlags\(historyRef\.current\)\.canUndo\) return;/);
  assert.match(undoRedo, /if \(!historyFlags\(historyRef\.current\)\.canRedo\) return;/);
});

/* ───────────────────────── E3: Vegas operations ───────────────────────── */

test("E3: S split keeps both halves non-destructive and preserves source ranges", () => {
  const asset = {
    id: "a1",
    name: "a.mp4",
    kind: "video" as const,
    path: "/a.mp4",
    durationSec: 20,
    width: 1920,
    height: 1080,
    fps: 60,
    hasAudio: true,
    sizeBytes: 10,
  };
  let project = model.createBlankProject();
  const trackId = project.tracks[0].id;
  const clip = model.mediaClipFromAsset(asset, "video", 0, "c1");
  project = model.addClip(project, trackId, clip);
  const { project: split, rightId } = model.splitClipAt(project, "c1", 3);
  assert.ok(rightId, "split did not produce a right half");
  const left = model.locateClip(split, "c1")!.clip;
  const right = model.locateClip(split, rightId!)!.clip;
  assert.equal(left.start, 0);
  assert.ok(Math.abs(left.duration - 3) < 1e-6);
  assert.equal(right.start, 3);
  assert.ok(Math.abs(right.sourceStart - 3) < 1e-6, "right half must advance sourceStart");
  assert.ok(Math.abs(left.duration + right.duration - clip.duration) < 1e-6);
  // splitting outside the clip / at the very edge is rejected
  assert.equal(model.splitClipAt(project, "c1", 0.01).rightId, null);
  assert.equal(model.splitClipAt(project, "c1", 99).rightId, null);
});

test("E3: split exactly on a keyframe keeps the boundary keyframe on both halves", () => {
  let project = model.createBlankProject();
  const trackId = project.tracks[0].id;
  const base = model.blankClip({ id: "kf1", start: 2, duration: 8 });
  base.keyframes = [
    model.makeKeyframe(0, { scale: 1 }),
    { ...model.makeKeyframe(4, { scale: 2 }), id: "kf-boundary" },
    model.makeKeyframe(8, { scale: 1.5 }),
  ];
  project = model.addClip(project, trackId, base);
  // split at 6 => local 4, exactly on the middle keyframe
  const { project: split, rightId } = model.splitClipAt(project, "kf1", 6);
  assert.ok(rightId, "split did not produce a right half");
  const left = model.locateClip(split, "kf1")!.clip;
  const right = model.locateClip(split, rightId!)!.clip;
  // boundary keyframe survives at the left's last frame and the right's time 0
  assert.deepEqual(left.keyframes.map((k) => k.at), [0, 4]);
  assert.deepEqual(right.keyframes.map((k) => k.at), [0, 4]);
  assert.equal(left.keyframes[1].scale, 2);
  assert.equal(right.keyframes[0].scale, 2);
  assert.notEqual(right.keyframes[0].id, "kf-boundary", "right copy must use a fresh keyframe id");
  // transform stays continuous across the cut instead of snapping to 0/default
  assert.equal(model.transformAt(left, 4).scale, 2);
  assert.equal(model.transformAt(right, 0).scale, 2);
  // only the boundary is duplicated; no other keyframe is lost or cloned
  assert.equal(left.keyframes.length + right.keyframes.length, base.keyframes.length + 1);
});

test("E3: head trimming a keyframed clip keeps the animation anchored at the cut", () => {
  let project = model.createBlankProject("kf-head-cut");
  const trackId = project.tracks[0].id;
  const base = model.blankClip({ id: "kf-cut", start: 0, duration: 4 });
  base.keyframes = [
    { ...model.makeKeyframe(0, { scale: 0.3 }), id: "k0", easing: "linear" },
    { ...model.makeKeyframe(2, { scale: 0.9 }), id: "k1", easing: "linear" },
    { ...model.makeKeyframe(4, { scale: 0.3 }), id: "k2", easing: "linear" },
  ];
  project = model.addClip(project, trackId, base);

  // Head trim on a keyframe boundary must equal splitClipAt() + discard-left:
  // the animation stays glued to the same timeline/source moments instead of
  // sliding later, and keyframes past the new duration must not collapse onto
  // the last frame (the pre-fix trim left [0,2,4] in place, so normalizeProject
  // clamped the 4s keyframe onto 2s and flattened the whole curve to 0.3).
  const trimmed = model.trimClip(project, "kf-cut", "start", 2);
  const trimmedClip = model.locateClip(trimmed, "kf-cut")!.clip;
  assert.equal(trimmedClip.start, 2);
  assert.ok(Math.abs(trimmedClip.duration - 2) < 1e-9);
  assert.deepEqual(trimmedClip.keyframes.map((k) => k.at), [0, 2]);
  assert.deepEqual(trimmedClip.keyframes.map((k) => k.scale), [0.9, 0.3]);
  assert.deepEqual(trimmedClip.keyframes.map((k) => k.id), ["k1", "k2"], "surviving keyframes keep their ids");
  const split = model.splitClipAt(project, "kf-cut", 2);
  const splitRight = model.locateClip(split.project, split.rightId!)!.clip;
  assert.deepEqual(
    trimmedClip.keyframes.map((k) => [k.at, k.scale]),
    splitRight.keyframes.map((k) => [k.at, k.scale]),
    "head trim must match the split right half",
  );
  for (const t of [2, 2.5, 3, 3.5]) {
    assert.ok(
      Math.abs(model.transformAt(trimmedClip, t - 2).scale - model.transformAt(base, t).scale) < 1e-9,
      `trimmed animation drifted from the source at timeline ${t}`,
    );
  }

  // Trimming between keyframes samples the in-point value so the first frame
  // keeps what the clip showed there (pre-fix it snapped to the last keyframe).
  const between = model.trimClip(project, "kf-cut", "start", 2.5);
  const betweenClip = model.locateClip(between, "kf-cut")!.clip;
  assert.deepEqual(betweenClip.keyframes.map((k) => k.at), [0, 1.5]);
  assert.ok(Math.abs(betweenClip.keyframes[0].scale - 0.75) < 1e-9);
  assert.ok(Math.abs(betweenClip.keyframes[1].scale - 0.3) < 1e-9);
  assert.equal(betweenClip.keyframes[0].easing, "linear", "sampled in-point keeps the segment easing");
  for (const t of [2.5, 3, 3.5]) {
    assert.ok(
      Math.abs(model.transformAt(betweenClip, t - 2.5).scale - model.transformAt(base, t).scale) < 1e-9,
      `between-keyframe trim drifted at timeline ${t}`,
    );
  }
  // The split right half of the same cut starts with the same sampled value.
  const splitBetween = model.splitClipAt(project, "kf-cut", 2.5);
  const splitBetweenRight = model.locateClip(splitBetween.project, splitBetween.rightId!)!.clip;
  assert.ok(Math.abs(model.transformAt(splitBetweenRight, 0).scale - 0.75) < 1e-9);
  assert.ok(Math.abs(model.transformAt(splitBetweenRight, 0.5).scale - 0.6) < 1e-9);

  // Trimming past the last keyframe keeps the value at the new in-point and
  // preserves the remaining half second of the original curve to the tail.
  const tail = model.trimClip(project, "kf-cut", "start", 3.5);
  const tailClip = model.locateClip(tail, "kf-cut")!.clip;
  assert.deepEqual(tailClip.keyframes.map((k) => k.at), [0, 0.5]);
  assert.ok(Math.abs(tailClip.keyframes[0].scale - model.transformAt(base, 3.5).scale) < 1e-9);
  assert.ok(Math.abs(tailClip.keyframes[1].scale - 0.3) < 1e-9);

  // Extending a non-media head back shifts the surviving keyframes later so
  // they stay on the same timeline moments instead of jumping left.
  const textBase = model.blankClip({ id: "kf-text", kind: "text", start: 0, duration: 4 });
  textBase.keyframes = [
    { ...model.makeKeyframe(0, { scale: 0.3 }), easing: "linear" },
    { ...model.makeKeyframe(2, { scale: 0.9 }), easing: "linear" },
    { ...model.makeKeyframe(4, { scale: 0.3 }), easing: "linear" },
  ];
  let textProject = model.addClip(project, trackId, textBase);
  textProject = model.trimClip(textProject, "kf-text", "start", 2);
  textProject = model.trimClip(textProject, "kf-text", "start", 1);
  const extended = model.locateClip(textProject, "kf-text")!.clip;
  assert.equal(extended.start, 1);
  assert.ok(Math.abs(extended.duration - 3) < 1e-9);
  assert.deepEqual(extended.keyframes.map((k) => k.at), [1, 3]);
  assert.ok(Math.abs(model.transformAt(extended, 1).scale - 0.9) < 1e-9, "timeline 2 keeps the 0.9 keyframe");

});

test("E3: end trimming a keyframed clip preserves the curve and cut-frame value", () => {
  let project = model.createBlankProject("kf-end-cut");
  const trackId = project.tracks[0].id;
  const base = model.blankClip({ id: "kf-end", start: 0, duration: 4 });
  base.keyframes = [
    { ...model.makeKeyframe(0, { scale: 0.3, posX: -0.2 }), id: "k0", easing: "linear" },
    { ...model.makeKeyframe(2, { scale: 0.9, posX: 0.3 }), id: "k1", easing: "linear" },
    { ...model.makeKeyframe(4, { scale: 0.3, posX: 0.0 }), id: "k2", easing: "linear" },
  ];
  project = model.addClip(project, trackId, base);

  // Cutting the end between keyframes must sample the transform that was on
  // screen at the new out-point and keep the exact same curve before it. The
  // old trim left at=4 on a 3s clip, so normalizeProject clamped it to 3 and
  // compressed 2..4 into 2..3, changing every frame from 2.0 through 3.0.
  const trimmed = model.trimClip(project, "kf-end", "end", 3);
  const clip = model.locateClip(trimmed, "kf-end")!.clip;
  assert.deepEqual(clip.keyframes.map((k) => k.at), [0, 2, 3]);
  assert.deepEqual(clip.keyframes.map((k) => k.scale), [0.3, 0.9, 0.6]);
  assert.deepEqual(clip.keyframes.map((k) => k.id), ["k0", "k1", clip.keyframes[2].id]);
  assert.equal(clip.keyframes[2].easing, "linear", "the cut keeps the segment's outgoing easing");
  for (const t of [0, 0.5, 1, 1.5, 2, 2.1, 2.2, 2.5, 2.8, 2.9, 3]) {
    const before = model.transformAt(base, t);
    const after = model.transformAt(clip, t);
    assert.ok(Math.abs(before.scale - after.scale) < 1e-9, `scale drifted at ${t}s`);
    assert.ok(Math.abs(before.posX - after.posX) < 1e-9, `posX drifted at ${t}s`);
  }

  // Landing exactly on an existing keyframe keeps that keyframe's value and id
  // on the new boundary instead of sampling the outgoing segment.
  const exact = model.trimClip(project, "kf-end", "end", 2);
  const exactClip = model.locateClip(exact, "kf-end")!.clip;
  assert.deepEqual(exactClip.keyframes.map((k) => k.at), [0, 2]);
  assert.deepEqual(exactClip.keyframes.map((k) => k.scale), [0.3, 0.9]);
  assert.equal(exactClip.keyframes[1].id, "k1");
  assert.equal(model.transformAt(exactClip, 2).scale, 0.9);

  // Ease-in-out segments sample the exact cut-frame value (0.6 at the 2s..4s
  // midpoint) instead of jumping to the future 0.3 endpoint, and keep the
  // outgoing easing on the new boundary keyframe. A partial smoothstep is not
  // representable by one keyframe pair, so the surviving span only matches the
  // pre-trim curve at its two endpoints.
  let easedProject = model.createBlankProject("kf-end-eased");
  const easedBase = model.blankClip({ id: "kf-eased", start: 0, duration: 4 });
  easedBase.keyframes = [
    { ...model.makeKeyframe(0, { scale: 0.3 }), id: "e0", easing: "ease-in-out" },
    { ...model.makeKeyframe(2, { scale: 0.9 }), id: "e1", easing: "ease-in-out" },
    { ...model.makeKeyframe(4, { scale: 0.3 }), id: "e2", easing: "ease-in-out" },
  ];
  easedProject = model.addClip(easedProject, easedProject.tracks[0].id, easedBase);
  const easedTrimmed = model.trimClip(easedProject, "kf-eased", "end", 3);
  const easedClip = model.locateClip(easedTrimmed, "kf-eased")!.clip;
  assert.ok(Math.abs(easedClip.keyframes[2].scale - 0.6) < 1e-9, "eased cut value must be sampled");
  assert.equal(easedClip.keyframes[2].easing, "ease-in-out");
  assert.ok(Math.abs(model.transformAt(easedClip, 2).scale - 0.9) < 1e-9);
  assert.ok(Math.abs(model.transformAt(easedClip, 3).scale - model.transformAt(easedBase, 3).scale) < 1e-9);
  assert.ok(
    Math.abs(
      model.transformAt(easedClip, 2.25).scale
        - (0.9 + (0.6 - 0.9) * model.easingValue(0.25, "ease-in-out")),
    ) < 1e-9,
    "the sampled tail keeps the segment's ease-in-out shape",
  );

  // The inspector duration box is the same non-destructive out-point edit.
  const inspector = model.updateClip(project, "kf-end", { duration: 3 });
  const inspectorClip = model.locateClip(inspector, "kf-end")!.clip;
  assert.deepEqual(inspectorClip.keyframes.map((k) => k.at), [0, 2, 3]);
  assert.ok(Math.abs(inspectorClip.keyframes[2].scale - 0.6) < 1e-9);
  assert.equal(
    model.updateClip(trimmed, "kf-end", { duration: 3 }),
    trimmed,
    "re-applying the same duration must not bake a second boundary keyframe",
  );

  // Stretching the end back out does not pull a removed keyframe back from the
  // dead: the visible curve is the trimmed one, and no keyframe is clamped.
  const stretched = model.trimClip(trimmed, "kf-end", "end", 5);
  const stretchedClip = model.locateClip(stretched, "kf-end")!.clip;
  assert.deepEqual(stretchedClip.keyframes.map((k) => k.at), [0, 2, 3]);
  assert.ok(Math.abs(model.transformAt(stretchedClip, 4).scale - 0.6) < 1e-9);
});

test("E3: adding a keyframe at an existing time reuses it instead of creating a duplicate", () => {
  let project = model.createBlankProject("dup-keyframes");
  const trackId = project.tracks[0].id;
  const clip = model.blankClip({ id: "dup-clip", start: 2, duration: 4 });
  clip.keyframes = [
    { ...model.makeKeyframe(0, { scale: 1 }), easing: "linear" },
    { ...model.makeKeyframe(1, { scale: 2 }), easing: "linear" },
    { ...model.makeKeyframe(4, { scale: 4 }), easing: "linear" },
  ];
  project = model.addClip(project, trackId, clip);

  const existingId = model.locateClip(project, "dup-clip")!.clip.keyframes[1].id;
  const result = model.addKeyframeAt(project, "dup-clip", 3);
  assert.equal(result.keyframeId, existingId, "existing keyframe at the playhead must be selected");
  assert.equal(result.project, project, "adding on an existing keyframe must not create an undo step");
  assert.equal(
    model.locateClip(result.project, "dup-clip")!.clip.keyframes.length,
    3,
    "duplicate keyframe timestamp must not be appended",
  );
});

test("E3: adding a keyframe does not bake clip fades or transitions into its opacity", () => {
  // Pre-fix addKeyframeAt() sampled transformAt(), which multiplies the
  // clip's fade/transition envelope into opacity. The new keyframe therefore
  // stored the faded value and transformAt() multiplied the same fade a
  // second time, collapsing the whole opacity curve.
  let project = model.createBlankProject("kf-add-fade");
  const trackId = project.tracks[0].id;
  const clip = model.blankClip({
    id: "c1",
    start: 0,
    duration: 4,
    opacity: 1,
    fadeIn: 1,
    fadeOut: 1,
    transition: "none",
    keyframes: [],
  });
  project = model.addClip(project, trackId, clip);
  const times = [0, 0.25, 0.5, 0.75, 1, 2, 3, 3.5, 4];
  const before = model.locateClip(project, "c1")!.clip;
  const beforeAlpha = times.map((t) => model.transformAt(before, t).opacity);
  const added = model.addKeyframeAt(project, "c1", 0.5);
  assert.ok(added.keyframeId, "middle keyframe must be created");
  const after = model.locateClip(added.project, "c1")!.clip;
  assert.deepEqual(after.keyframes.map((k) => k.at), [0, 0.5, 4]);
  assert.ok(
    after.keyframes.every((k) => Math.abs(k.opacity - 1) < 1e-9),
    "new keyframes must store the clip/keyframe opacity without the fade envelope",
  );
  for (const [index, t] of times.entries()) {
    assert.ok(
      Math.abs(model.transformAt(after, t).opacity - beforeAlpha[index]) < 1e-9,
      `adding a keyframe changed the fade-in/out opacity at ${t}s`,
    );
  }

  // Existing keyframe curve: the sampled middle keyframe must be fade-free and
  // inherit the segment's outgoing easing so adding a key does not linearize
  // or ease a segment that was linear.
  let curved = model.createBlankProject("kf-add-fade-existing");
  curved = model.addClip(curved, curved.tracks[0].id, model.blankClip({
    id: "c1",
    start: 0,
    duration: 4,
    opacity: 0.8,
    fadeIn: 1,
    fadeOut: 1,
    transition: "none",
    keyframes: [
      { ...model.makeKeyframe(0, { opacity: 0.4 }), easing: "linear" },
      { ...model.makeKeyframe(4, { opacity: 1 }), easing: "linear" },
    ],
  }));
  const curvedBefore = model.locateClip(curved, "c1")!.clip;
  const curvedBeforeAlpha = times.map((t) => model.transformAt(curvedBefore, t).opacity);
  const curvedAdded = model.addKeyframeAt(curved, "c1", 0.5);
  const curvedAfter = model.locateClip(curvedAdded.project, "c1")!.clip;
  const middle = curvedAfter.keyframes.find((k) => Math.abs(k.at - 0.5) <= 1e-9)!;
  assert.ok(middle, "existing-keyframe path must append the middle keyframe");
  assert.ok(
    Math.abs(middle.opacity - (0.4 + (1 - 0.4) * 0.125)) < 1e-9,
    `middle keyframe opacity must follow the unfaded curve, got ${middle.opacity}`,
  );
  assert.equal(middle.easing, "linear", "new keyframe must keep the segment easing");
  for (const [index, t] of times.entries()) {
    assert.ok(
      Math.abs(model.transformAt(curvedAfter, t).opacity - curvedBeforeAlpha[index]) < 1e-9,
      `adding a keyframe changed the existing keyframe+fade opacity at ${t}s`,
    );
  }

  // Transition/auto-crossfade fade: transitionAlpha() must never be baked in.
  let mixed = model.createBlankProject("kf-add-fade-transition");
  const videoTrack = mixed.tracks.find((track) => track.kind === "video")!.id;
  mixed = model.addClip(mixed, videoTrack, model.blankClip({ id: "c1", start: 0, duration: 4, opacity: 0.8, fadeIn: 1, fadeOut: 0.5, crossfade: 1, transition: "fade", transitionDuration: 1.5 }));
  mixed = model.addClip(mixed, videoTrack, model.blankClip({ id: "next", start: 3, duration: 2 }));
  const mixedBefore = model.locateClip(mixed, "c1")!.clip;
  const mixedSiblings = model.locateClip(mixed, "c1")!.track.clips;
  const mixedBeforeAlpha = times.map((t) => model.transformAt(mixedBefore, t, mixedSiblings).opacity);
  const mixedAdded = model.addKeyframeAt(mixed, "c1", 0.5);
  const mixedAfter = model.locateClip(mixedAdded.project, "c1")!.clip;
  const mixedSiblingsAfter = model.locateClip(mixedAdded.project, "c1")!.track.clips;
  assert.ok(
    mixedAfter.keyframes.every((k) => Math.abs(k.opacity - 0.8) < 1e-9),
    "transition/envelope opacity must not be baked into new keyframes",
  );
  for (const [index, t] of times.entries()) {
    assert.ok(
      Math.abs(model.transformAt(mixedAfter, t, mixedSiblingsAfter).opacity - mixedBeforeAlpha[index]) < 1e-9,
      `adding a keyframe changed the transition opacity at ${t}s`,
    );
  }
});

test("E3: persisted duplicate keyframe times are canonicalized before preview evaluation", () => {
  let project = model.createBlankProject("dup-keyframes-normalize");
  const trackId = project.tracks[0].id;
  const clip = model.blankClip({ id: "dup-normalize", start: 0, duration: 2 });
  clip.keyframes = [
    { ...model.makeKeyframe(0, { scale: 1 }), id: "k0", easing: "linear" },
    { ...model.makeKeyframe(1, { scale: 2 }), id: "k1", easing: "linear" },
    { ...model.makeKeyframe(1, { scale: 3 }), id: "k1-later", easing: "linear" },
    { ...model.makeKeyframe(2, { scale: 4 }), id: "k2", easing: "linear" },
  ];
  project = model.addClip(project, trackId, clip);

  const clean = model.normalizeProject(project);
  const keyframes = model.locateClip(clean, "dup-normalize")!.clip.keyframes;
  assert.deepEqual(keyframes.map((k) => k.at), [0, 1, 2]);
  assert.deepEqual(keyframes.map((k) => k.id), ["k0", "k1-later", "k2"], "the later value wins");
  assert.equal(model.transformAt(model.locateClip(clean, "dup-normalize")!.clip, 1.5).scale, 3.5);
  assert.equal(
    JSON.stringify(model.normalizeProject(model.cloneProject(clean))),
    JSON.stringify(clean),
    "keyframe deduplication must be idempotent",
  );
});

test("E3: non-finite keyframe times are rejected instead of persisting NaN", () => {
  let project = model.createBlankProject("kf-nan");
  const trackId = project.tracks[0].id;
  const clip = model.blankClip({ id: "kf-nan-clip", start: 2, duration: 4 });
  clip.keyframes = [model.makeKeyframe(1, { scale: 1.5 })];
  project = model.addClip(project, trackId, clip);
  const before = model.locateClip(project, "kf-nan-clip")!.clip.keyframes.length;
  for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
    const result = model.addKeyframeAt(project, "kf-nan-clip", bad);
    assert.equal(result.keyframeId, null, "non-finite keyframe input must not report a fake match");
    const stored = model.locateClip(result.project, "kf-nan-clip")!.clip;
    assert.equal(stored.keyframes.length, before, "non-finite keyframe input must not append a keyframe");
    assert.ok(stored.keyframes.every((k) => Number.isFinite(k.at)), "stored keyframe times must stay finite");
  }
});

test("E3: non-finite keyframe updates are no-ops instead of persisting NaN", () => {
  let project = model.createBlankProject("kf-update-nan");
  const trackId = project.tracks[0].id;
  const clip = model.blankClip({ id: "kf-update-clip", start: 2, duration: 4 });
  const keyframe = model.makeKeyframe(1, { scale: 1.5 });
  clip.keyframes = [keyframe];
  project = model.addClip(project, trackId, clip);

  for (const patch of [
    { at: Number.NaN },
    { scale: Number.NaN },
    { opacity: Number.NaN },
    { posX: Number.NaN },
    { rotation: Number.NaN },
  ]) {
    assert.equal(
      model.updateKeyframe(project, "kf-update-clip", keyframe.id, patch),
      project,
      "invalid keyframe updates must leave the project untouched",
    );
    const stored = model.locateClip(project, "kf-update-clip")!.clip.keyframes[0];
    assert.ok(Number.isFinite(stored.at));
    assert.ok(Number.isFinite(stored.scale));
    assert.ok(Number.isFinite(stored.opacity));
    assert.ok(Number.isFinite(stored.posX));
    assert.ok(Number.isFinite(stored.rotation));
  }

  // Finite updates still clamp at the keyframe bounds.
  const clamped = model.locateClip(
    model.updateKeyframe(project, "kf-update-clip", keyframe.id, { scale: 99, opacity: -1, at: 99 }),
    "kf-update-clip",
  )!.clip.keyframes[0];
  assert.equal(clamped.at, 4);
  assert.equal(clamped.scale, 4);
  assert.equal(clamped.opacity, 0);
});

test("E3: split accepts halves exactly at MIN_CLIP_SEC and rejects non-finite cuts", () => {
  let project = model.createBlankProject();
  const trackId = project.tracks[0].id;
  project = model.addClip(project, trackId, model.blankClip({ id: "tiny", start: 0, duration: 0.2 }));
  // 0.2s clip split in half => both halves are exactly MIN_CLIP_SEC (0.1s)
  const { project: half, rightId } = model.splitClipAt(project, "tiny", 0.1);
  assert.ok(rightId, "exact minimum-duration halves must be allowed");
  const left = model.locateClip(half, "tiny")!.clip;
  const right = model.locateClip(half, rightId!)!.clip;
  assert.ok(Math.abs(left.duration - model.MIN_CLIP_SEC) < 1e-9);
  assert.ok(Math.abs(right.duration - model.MIN_CLIP_SEC) < 1e-9);
  assert.ok(Math.abs(left.duration + right.duration - 0.2) < 1e-9);

  // 5s clip: cuts exactly 0.1s from either edge are legal, 0.09s is not
  const five = model.addClip(project, trackId, model.blankClip({ id: "five", start: 0, duration: 5 }));
  assert.equal(model.splitClipAt(five, "five", 0.09).rightId, null);
  const nearStart = model.splitClipAt(five, "five", model.MIN_CLIP_SEC);
  assert.ok(nearStart.rightId);
  assert.ok(Math.abs(model.locateClip(nearStart.project, "five")!.clip.duration - model.MIN_CLIP_SEC) < 1e-9);
  const nearEnd = model.splitClipAt(five, "five", 5 - model.MIN_CLIP_SEC);
  assert.ok(nearEnd.rightId);
  assert.ok(Math.abs(model.locateClip(nearEnd.project, nearEnd.rightId!)!.clip.duration - model.MIN_CLIP_SEC) < 1e-9);
  assert.equal(model.splitClipAt(five, "five", 5 - 0.09).rightId, null);

  // non-finite cut times must be a no-op rather than corrupting the clip
  for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
    const cut = model.splitClipAt(five, "five", bad);
    assert.equal(cut.rightId, null);
    assert.equal(model.locateClip(cut.project, "five")!.clip.duration, 5);
    assert.equal(cut.project.tracks[0].clips.length, five.tracks[0].clips.length);
  }
});

test("E3: split keeps fades on the original clip edges and preserves the seam envelope", () => {
  let project = model.createBlankProject("split-fades");
  project.width = 320;
  project.height = 180;
  project.fps = 30;
  project.autoCrossfade = false;
  const trackId = project.tracks.find((track) => track.kind === "video")!.id;
  project = model.addClip(
    project,
    trackId,
    model.blankClip({
      id: "fade-split",
      start: 0,
      duration: 5,
      fadeIn: 1,
      fadeOut: 0.5,
      transition: "fade",
      transitionDuration: 1,
    }),
  );
  // A non-overlapping sibling keeps the one-click transition active both
  // before and after the split (transitionAlpha requires >= 2 track clips).
  project = model.addClip(project, trackId, model.blankClip({ id: "fade-tail", start: 6, duration: 1 }));
  const before = model.locateClip(project, "fade-split")!.clip;
  const beforeClips = project.tracks.find((track) => track.id === trackId)!.clips;
  const times = [0, 0.5, 1, 1.5, 2.4, 2.5, 2.6, 3.5, 4, 4.5, 4.9];
  const beforeAlpha = times.map((time) => model.transitionAlpha(before, beforeClips, time));

  const { project: split, rightId } = model.splitClipAt(project, "fade-split", 2.5);
  assert.ok(rightId, "split did not produce a right half");
  const left = model.locateClip(split, "fade-split")!.clip;
  const right = model.locateClip(split, rightId!)!.clip;
  const splitClips = split.tracks.find((track) => track.id === trackId)!.clips;

  // Splitting is a pure cut: the preview/export envelope before and after the
  // edit must agree at every sample, including the cut itself. Copying fadeIn
  // onto the right half or keeping fadeOut/transition on the left created a
  // spurious dip to zero opacity/gain at the seam.
  for (let i = 0; i < times.length; i++) {
    const time = times[i];
    const afterAlpha =
      time < 2.5
        ? model.transitionAlpha(left, splitClips, time)
        : model.transitionAlpha(right, splitClips, time - 2.5);
    assert.ok(
      Math.abs(afterAlpha - beforeAlpha[i]) < 1e-9,
      `split changed the fade envelope at ${time}s: ${beforeAlpha[i]} -> ${afterAlpha}`,
    );
  }
  // Fade-in is anchored to the original start edge (left); fade-out and the
  // one-click out transition are anchored to the original end edge (right).
  assert.equal(left.fadeIn, 1);
  assert.equal(left.fadeOut, 0);
  assert.equal(left.transition, "none");
  assert.equal(right.fadeIn, 0);
  assert.equal(right.fadeOut, 0.5);
  assert.equal(right.transition, "fade");
  assert.equal(right.transitionDuration, 1);
  // Audio consumes the same envelope; the seam must stay at full gain.
  const beforeSeamGain = model.clipAudioGain(before, 2.5, false, 0, beforeClips);
  const afterSeamGain = model.clipAudioGain(right, 0, false, 0, splitClips);
  assert.ok(Math.abs(afterSeamGain - beforeSeamGain) < 1e-9, "split introduced an audio gain dip at the cut");
});

test("E1: marker times are sanitized at the non-finite/negative boundary", () => {
  let project = model.createBlankProject("markers");
  project = model.addClip(project, project.tracks[0].id, model.blankClip({ id: "m1", start: 0, duration: 4 }));
  project = model.addMarker(project, 5, "later");
  project = model.addMarker(project, -3, "negative");
  project = model.addMarker(project, Number.NaN, "nan");
  project = model.addMarker(project, Number.POSITIVE_INFINITY, "inf");
  assert.deepEqual(project.markers.map((m) => m.time), [0, 0, 0, 5]);
  assert.ok(project.markers.every((m) => Number.isFinite(m.time) && m.time >= 0));
  assert.equal(model.projectDuration(project), 5);
  assert.ok(Number.isFinite(model.timelineLength(project)));

  // imported events without an offset must not poison the timeline with NaN
  const imported = model.createProjectFromClip({
    id: "clip-ev",
    path: "/media/ev.mp4",
    durationSec: 12,
    events: [{ kind: "kill", offsetS: undefined as unknown as number }, { kind: "goal", offsetS: 3 }],
  });
  assert.ok(imported.markers.every((m) => Number.isFinite(m.time) && m.time >= 0));
  assert.equal(model.projectDuration(imported), 12);
  assert.ok(Number.isFinite(model.timelineLength(imported)));

  // normalizeProject sanitizes corrupted saved markers and stays idempotent
  const raw = JSON.parse(JSON.stringify(project));
  raw.markers.push({ id: "bad", time: null, label: "", kind: "marker" });
  const clean = model.normalizeProject(raw);
  assert.ok(clean.markers.every((m) => Number.isFinite(m.time) && m.time >= 0 && m.label.trim().length > 0));
  const again = model.normalizeProject(JSON.parse(JSON.stringify(clean)));
  assert.equal(JSON.stringify(again), JSON.stringify(clean));
});

test("E3: re-extending a trimmed in-point reveals hidden source instead of adding tail freeze", () => {
  const asset = {
    id: "a-trim",
    name: "trim.mp4",
    kind: "video" as const,
    path: "/trim.mp4",
    durationSec: 10,
    width: 1920,
    height: 1080,
    fps: 60,
    hasAudio: true,
    sizeBytes: 10,
  };
  let project = model.createBlankProject();
  const trackId = project.tracks[0].id;
  project = model.addClip(project, trackId, model.mediaClipFromAsset(asset, "video", 0, "t1"));

  // trim the in-point to +2s, then pull the edge back out to 0
  project = model.trimClip(project, "t1", "start", 2);
  project = model.trimClip(project, "t1", "start", 0);
  let c = model.locateClip(project, "t1")!.clip;
  assert.equal(c.start, 0);
  assert.ok(Math.abs(c.duration - 10) < 1e-6, "duration must be restored");
  assert.ok(Math.abs(c.sourceStart) < 1e-6, "sourceStart must return to the media start");
  assert.ok(Math.abs(c.sourceSpan - 10) < 1e-6, "sourceSpan must be restored");
  assert.ok(Math.abs(c.freeze) < 1e-6, "extending the head must not create a tail freeze");

  // a real tail freeze (2s) must survive trimming the in-point in and back out
  project = model.setClipFreeze(project, "t1", 2); // duration 12, base 10, freeze 2
  project = model.trimClip(project, "t1", "start", 2); // source 2..10, base 8, freeze 2
  c = model.locateClip(project, "t1")!.clip;
  assert.ok(Math.abs(c.freeze - 2) < 1e-6);
  project = model.trimClip(project, "t1", "start", 0);
  c = model.locateClip(project, "t1")!.clip;
  assert.equal(c.start, 0);
  assert.ok(Math.abs(c.duration - 12) < 1e-6);
  assert.ok(Math.abs(c.sourceStart) < 1e-6);
  assert.ok(Math.abs(c.sourceSpan - 10) < 1e-6);
  assert.ok(Math.abs(c.freeze - 2) < 1e-6, "existing tail freeze must survive");

  // a clip already anchored at the media source start resists extending earlier
  const anchored = model.addClip(project, trackId, {
    ...model.blankClip({ id: "t2", start: 4, duration: 6 }),
    kind: "media",
    assetId: "a-trim",
    sourceStart: 0,
    sourceSpan: 6,
    speed: 1,
    freeze: 0,
  });
  const pinned = model.locateClip(model.trimClip(anchored, "t2", "start", 1), "t2")!.clip;
  assert.equal(pinned.start, 4, "cannot reveal source before sourceStart 0");
  assert.ok(Math.abs(pinned.duration - 6) < 1e-6);
  assert.ok(Math.abs(pinned.freeze) < 1e-6);
});

test("E3: trimming the out-point inside a tail freeze shortens freeze before source", () => {
  const asset = {
    id: "a-out-freeze",
    name: "out-freeze.mp4",
    kind: "video" as const,
    path: "/out-freeze.mp4",
    durationSec: 10,
    width: 1920,
    height: 1080,
    fps: 60,
    hasAudio: true,
    sizeBytes: 10,
  };
  let project = model.createBlankProject("out-freeze");
  const trackId = project.tracks[0].id;
  project = model.addClip(project, trackId, model.mediaClipFromAsset(asset, "video", 0, "o1"));

  // 10s source + 5s tail freeze = 15s; trimming to 12s removes 3s of freeze only.
  project = model.setClipFreeze(project, "o1", 5);
  project = model.trimClip(project, "o1", "end", 12);
  let clip = model.locateClip(project, "o1")!.clip;
  assert.ok(Math.abs(clip.duration - 12) < 1e-6);
  assert.ok(Math.abs(clip.sourceSpan - 10) < 1e-6, "trimming the freeze must not discard source frames");
  assert.ok(Math.abs(clip.freeze - 2) < 1e-6);

  // Re-extending the out-point restores the original tail freeze without changing source.
  project = model.trimClip(project, "o1", "end", 15);
  clip = model.locateClip(project, "o1")!.clip;
  assert.ok(Math.abs(clip.sourceSpan - 10) < 1e-6);
  assert.ok(Math.abs(clip.freeze - 5) < 1e-6);

  // Trimming inside the source removes the tail freeze before shortening source.
  project = model.trimClip(project, "o1", "end", 8);
  clip = model.locateClip(project, "o1")!.clip;
  assert.ok(Math.abs(clip.duration - 8) < 1e-6);
  assert.ok(Math.abs(clip.sourceSpan - 8) < 1e-6);
  assert.ok(Math.abs(clip.freeze) < 1e-6);
});

test("E3: non-finite speed and freeze inputs are no-ops instead of collapsing the clip", () => {
  const asset = {
    id: "asset-effect-boundary",
    name: "effect-boundary.mp4",
    kind: "video" as const,
    path: "/effect-boundary.mp4",
    durationSec: 10,
    width: 1920,
    height: 1080,
    fps: 60,
    hasAudio: true,
    sizeBytes: 10,
  };
  let project = model.createBlankProject("effect-boundary");
  project = model.addClip(
    project,
    project.tracks[0].id,
    model.mediaClipFromAsset(asset, "video", 0, "effect-boundary"),
  );
  const original = model.locateClip(project, "effect-boundary")!.clip;
  for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
    assert.equal(model.changeClipSpeed(project, "effect-boundary", bad), project);
    assert.equal(model.setClipFreeze(project, "effect-boundary", bad), project);
  }
  const after = model.locateClip(project, "effect-boundary")!.clip;
  assert.equal(after.speed, original.speed);
  assert.equal(after.freeze, original.freeze);
  assert.ok(Math.abs(after.duration - original.duration) < 1e-6);
  // Finite requests still clamp/apply normally at the upper speed boundary.
  const fastest = model.changeClipSpeed(project, "effect-boundary", model.MAX_SPEED);
  assert.ok(Math.abs(model.locateClip(fastest, "effect-boundary")!.clip.duration - 2.5) < 1e-6);
});

test("E3: non-finite clip moves are no-ops instead of teleporting to zero", () => {
  let project = model.createBlankProject("move-boundary");
  const trackId = project.tracks[0].id;
  project = model.addClip(project, trackId, model.blankClip({ id: "move-target", start: 4, duration: 2 }));
  const overlayId = model.addTrack(project, "overlay").tracks.find((track) => track.kind === "overlay")!.id;

  // A broken drag coordinate must not reset the position or switch tracks.
  for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
    assert.equal(model.moveClip(project, "move-target", bad), project);
    assert.equal(model.moveClip(project, "move-target", bad, overlayId), project);
    const stored = model.locateClip(project, "move-target")!;
    assert.equal(stored.clip.start, 4);
    assert.equal(stored.track.id, trackId);
  }

  // Finite moves still work, and finite negative origins clamp at timeline zero.
  assert.equal(model.locateClip(model.moveClip(project, "move-target", 7), "move-target")!.clip.start, 7);
  assert.equal(model.locateClip(model.moveClip(project, "move-target", -3), "move-target")!.clip.start, 0);
});

test("E3: trimming the in-point into a tail freeze preserves the real source end", () => {
  const asset = {
    id: "a-freeze-trim",
    name: "freeze-trim.mp4",
    kind: "video" as const,
    path: "/freeze-trim.mp4",
    durationSec: 10,
    width: 1920,
    height: 1080,
    fps: 60,
    hasAudio: true,
    sizeBytes: 10,
  };
  let project = model.createBlankProject("freeze-trim");
  const trackId = project.tracks[0].id;
  project = model.addClip(project, trackId, model.mediaClipFromAsset(asset, "video", 0, "f1"));

  // 10s source + 5s tail freeze = 15s clip; trim 2s into the held tail.
  project = model.setClipFreeze(project, "f1", 5);
  project = model.trimClip(project, "f1", "start", 12);
  let clip = model.locateClip(project, "f1")!.clip;
  assert.equal(clip.start, 12);
  assert.ok(Math.abs(clip.duration - 3) < 1e-6);
  assert.ok(Math.abs(clip.sourceStart - 10) < 1e-6, "sourceStart must stop at the real source end");
  assert.ok(Math.abs(clip.sourceSpan) < 1e-6);
  assert.ok(Math.abs(clip.freeze - 3) < 1e-6);

  // Pulling the head back out may reveal only the real 10s source, not phantom seconds.
  project = model.trimClip(project, "f1", "start", 0);
  clip = model.locateClip(project, "f1")!.clip;
  assert.equal(clip.start, 2);
  assert.ok(Math.abs(clip.duration - 13) < 1e-6);
  assert.ok(Math.abs(clip.sourceStart) < 1e-6);
  assert.ok(Math.abs(clip.sourceSpan - 10) < 1e-6);
  assert.ok(Math.abs(clip.freeze - 3) < 1e-6);

  // Repeated trimming through the freeze must not accumulate phantom source either.
  project = model.trimClip(project, "f1", "start", 14);
  clip = model.locateClip(project, "f1")!.clip;
  assert.equal(clip.start, 14);
  assert.ok(Math.abs(clip.duration - 1) < 1e-6);
  assert.ok(Math.abs(clip.sourceStart - 10) < 1e-6);
  assert.ok(Math.abs(clip.sourceSpan) < 1e-6);
  assert.ok(Math.abs(clip.freeze - 1) < 1e-6);
});

test("E3: preview source target clamps freeze-only holds to the last source frame", () => {
  const asset = {
    id: "a-freeze-preview",
    name: "freeze-preview.mp4",
    kind: "video" as const,
    path: "/freeze-preview.mp4",
    durationSec: 2,
    width: 640,
    height: 360,
    fps: 15,
    hasAudio: false,
    sizeBytes: 10,
  };
  let project = model.createBlankProject("freeze-preview");
  project.assets = [asset];
  const trackId = project.tracks[0].id;
  project = model.addClip(project, trackId, model.mediaClipFromAsset(asset, "video", 0, "f1"));
  project = model.setClipFreeze(project, "f1", 5);
  // 2s source + 5s tail freeze = 7s; trimming 3.5s into the head leaves a
  // freeze-only clip whose sourceStart sits at the exclusive source end.
  project = model.trimClip(project, "f1", "start", 3.5);
  const clip = model.locateClip(project, "f1")!.clip;
  assert.ok(Math.abs(clip.sourceStart - 2) < 1e-6);
  assert.ok(Math.abs(clip.sourceSpan) < 1e-6);
  assert.ok(clip.freeze > 3);
  const lastFrame = 29 / 15;
  assert.ok(Math.abs(model.lastFrameTimestamp(2, 15) - lastFrame) < 1e-9);
  const target = model.previewSourceTarget(clip, 0, asset);
  assert.ok(
    Math.abs(target - lastFrame) < 1e-9,
    `freeze-only preview must stay on the last frame, got ${target}`,
  );
  // A freeze-only hold inside a longer source keeps its requested in-point.
  const mid = { ...clip, sourceStart: 1.0 };
  assert.equal(model.previewSourceTarget(mid, 0, asset), 1.0);
  // Normal playback inside the source is unchanged.
  const normal = { ...clip, sourceStart: 0, sourceSpan: 2, freeze: 0, duration: 2 };
  assert.equal(model.previewSourceTarget(normal, 1.0, asset), 1.0);
});

test("E3: off-grid trim in-point aligns preview video/audio with the FFmpeg export frame grid", () => {
  const asset = {
    id: "a-offgrid",
    name: "offgrid.mp4",
    kind: "video" as const,
    path: "/offgrid.mp4",
    durationSec: 2,
    width: 480,
    height: 270,
    fps: 30,
    hasAudio: true,
    channels: 2,
    sizeBytes: 10,
  };
  let project = model.createBlankProject("offgrid-trim");
  project.assets = [asset];
  project.fps = 30;
  const trackId = project.tracks[0].id;
  project = model.addClip(project, trackId, model.mediaClipFromAsset(asset, "video", 0, "offgrid"));
  // Inspector "원본 시작" step 0.05, or a split on an off-grid playhead:
  // 0.05 s at 30 fps is not a frame boundary.
  project = model.updateClip(project, "offgrid", { sourceStart: 0.05, duration: 1 });
  const clip = model.locateClip(project, "offgrid")!.clip;
  assert.equal(clip.sourceStart, 0.05);

  assert.equal(
    typeof model.alignSourceStartToFrame,
    "function",
    "preview must mirror the Rust align_source_start_to_frame() ceil grid",
  );
  assert.equal(typeof model.previewClipSourceStart, "function", "preview clip in-point helper missing");
  assert.equal(typeof model.previewSeekTime, "function", "preview media seek aim helper missing");

  // FFmpeg's accurate `-ss` keeps the first video frame whose PTS is at or
  // after the requested time: frame 2 = 0.066667 s at 30 fps. Rust
  // `align_source_start_to_frame()` snaps the input seek to that ceil grid.
  const aligned = 2 / 30;
  assert.ok(Math.abs(model.alignSourceStartToFrame(0.05, 30) - aligned) < 1e-9);
  assert.ok(
    Math.abs(model.previewClipSourceStart(clip, asset) - aligned) < 1e-9,
    "paired preview audio must start on the exported frame grid too",
  );
  assert.ok(
    Math.abs(model.previewSourceTarget(clip, 0, asset) - aligned) < 1e-9,
    `paused preview at clip start must target the exported first frame, got ${model.previewSourceTarget(clip, 0, asset)}`,
  );

  // Chromium truncates currentTime to whole microseconds and presents the
  // last video frame at or before it; 2/30 s = 66666.67 us would land on
  // 66666 us (frame 1). The preview seek aim must land inside frame 2.
  const seekTime = model.previewSeekTime(aligned);
  assert.ok(seekTime > aligned, "seek aim must aim past the truncated microsecond");
  assert.ok(seekTime < aligned + 1 / 30, "seek aim must stay inside the same frame");
  assert.ok(Math.trunc(seekTime * 1e6) >= Math.round(aligned * 1e6));

  // Frame-aligned in-points and normal playback keep their exact targets.
  assert.equal(model.previewSourceTarget({ ...clip, sourceStart: 0.1 }, 0, asset), 0.1);
  assert.equal(model.previewSourceTarget({ ...clip, sourceStart: 0 }, 0.5, asset), 0.5);
  // Audio clips and images never snap to a video frame grid.
  assert.equal(model.previewClipSourceStart({ ...clip, kind: "audio" as const }, asset), 0.05);
  assert.equal(
    model.previewClipSourceStart(clip, { kind: "image" as const, fps: 0 }),
    0.05,
  );

  // NTSC rates must survive persistence normalization: rounding 29.97 to 30
  // would move the ceil grid off the exported frame (10.0 s vs 300/29.97 s).
  const ntsc = model.normalizeProject({ ...project, assets: [{ ...asset, fps: 29.97 }] });
  assert.equal(ntsc.assets[0].fps, 29.97);
  assert.ok(Math.abs(model.alignSourceStartToFrame(10, 29.97) - 300 / 29.97) < 1e-6);
});

test("E3: preview keeps the exporter's final 40 ms instead of clamping at sourceSpan - 0.04", () => {
  const asset = {
    id: "a-tail-clamp",
    name: "tail-frame-60.mp4",
    kind: "video" as const,
    path: "/tail-frame-60.mp4",
    durationSec: 2,
    width: 480,
    height: 270,
    fps: 60,
    hasAudio: true,
    channels: 1,
    sizeBytes: 10,
  };
  let project = model.createBlankProject("tail-source-clamp");
  project.assets = [asset];
  project.fps = 60;
  const trackId = project.tracks[0].id;
  project = model.addClip(project, trackId, model.mediaClipFromAsset(asset, "video", 0, "tail"));
  const clip = model.locateClip(project, "tail")!.clip;
  assert.equal(clip.sourceStart, 0);
  assert.equal(clip.sourceSpan, 2);
  assert.equal(clip.speed, 1);

  // Rust/FFmpeg trims `start=0:duration=source_span`, so the export keeps the
  // final 40 ms. The preview used to clamp source time at sourceSpan - 0.04
  // (1.96 s), freezing picture and embedded audio two 60 fps frames early:
  // frames 118 (1.9667 s) and 119 (1.9833 s) never showed in the preview.
  assert.equal(typeof model.PREVIEW_SOURCE_END_EPSILON, "number");
  assert.equal(model.PREVIEW_SOURCE_END_EPSILON, 0.0001);
  const lastFrameTime = 119 / 60;
  const tailTarget = model.previewSourceTarget(clip, lastFrameTime, asset);
  assert.ok(
    Math.abs(tailTarget - lastFrameTime) < 1e-9,
    `preview must follow the full source span, got ${tailTarget}`,
  );
  assert.ok(tailTarget > 1.96, "preview must not clamp at the old 40 ms tail guard");
  assert.equal(
    Math.floor(model.previewSeekTime(tailTarget) * 60 + 1e-9),
    119,
    "preview seek must present the exporter's final 60 fps frame",
  );
  assert.ok(
    Math.abs(model.previewSourceTarget(clip, 1.97, asset) - 1.97) < 1e-9,
    "playback inside the final 40 ms must track the timeline",
  );

  // At the exact clip end only the sub-frame EOF guard remains: the target
  // stops 0.1 ms short of EOF (never seeking at/past the media duration) and
  // still lands inside frame 119.
  const endTarget = model.previewSourceTarget(clip, clip.duration, asset);
  assert.ok(
    Math.abs(endTarget - (clip.sourceSpan - model.PREVIEW_SOURCE_END_EPSILON)) < 1e-9,
    `clip-end preview target should be sourceSpan - epsilon, got ${endTarget}`,
  );
  assert.equal(
    Math.floor(model.previewSeekTime(endTarget) * 60 + 1e-9),
    119,
    "clip-end preview must still present the last exported frame",
  );

  // The explicit freeze-only EOF clamp is preserved.
  const freezeOnly = { ...clip, sourceStart: 2, sourceSpan: 0, freeze: 1, duration: 1 };
  assert.ok(
    Math.abs(model.previewSourceTarget(freezeOnly, 0.5, asset) - model.lastFrameTimestamp(2, 60)) < 1e-9,
    "freeze-only clip at the source end must hold the last decodable frame",
  );

  // The embedded-audio layer must share previewSourceTarget() with the video
  // layer instead of re-implementing its own 0.04 s tail clamp.
  const audioStart = preview.indexOf("function PreviewAudio");
  const audioEnd = preview.indexOf("function ActiveClipsBadge", audioStart);
  assert.ok(audioStart > 0 && audioEnd > audioStart, "PreviewAudio component missing");
  const audioPreview = preview.slice(audioStart, audioEnd);
  assert.ok(
    audioPreview.includes("const target = previewSourceTarget(clip, localTime, asset);"),
    "PreviewAudio must seek through the shared previewSourceTarget() helper",
  );
  assert.ok(
    !audioPreview.includes("clip.sourceSpan - 0.04"),
    "PreviewAudio must not re-introduce the 40 ms tail clamp",
  );
  assert.ok(
    audioPreview.includes('asset?: Pick<StudioAsset, "kind" | "durationSec" | "fps">'),
    "PreviewAudio needs durationSec for the freeze-only EOF clamp",
  );
});

test("E3: inspector duration edits keep source span and freeze consistent", () => {
  const asset = {
    id: "dur-asset",
    name: "a.mp4",
    kind: "video" as const,
    path: "/a.mp4",
    durationSec: 8,
    width: 1920,
    height: 1080,
    fps: 30,
    hasAudio: false,
    sizeBytes: 1,
  };
  let project = model.createBlankProject("dur-guard");
  project.assets = [asset];
  project = model.addClip(project, project.tracks[0].id, model.mediaClipFromAsset(asset, "video", 0, "m"));
  project = model.setClipFreeze(project, "m", 2);
  let clip = model.locateClip(project, "m")!.clip;
  assert.deepEqual([clip.duration, clip.sourceSpan, clip.freeze], [10, 8, 2]);

  // Shortening through the source (inspector duration box) must drop the source
  // span and freeze like an out-point trim, not leave an 8 s span on a 3 s clip.
  project = model.updateClip(project, "m", { duration: 3 });
  clip = model.locateClip(project, "m")!.clip;
  assert.deepEqual([clip.duration, clip.sourceSpan, clip.freeze], [3, 3, 0]);
  // Extending past the source turns the extra length into a freeze hold.
  project = model.updateClip(project, "m", { duration: 6 });
  clip = model.locateClip(project, "m")!.clip;
  assert.deepEqual([clip.duration, clip.sourceSpan, clip.freeze], [6, 3, 3]);
  // Shortening inside the freeze keeps every source frame and only trims the hold.
  project = model.updateClip(project, "m", { duration: 4 });
  clip = model.locateClip(project, "m")!.clip;
  assert.deepEqual([clip.duration, clip.sourceSpan, clip.freeze], [4, 3, 1]);
  // Function-style patches go through the same reconciliation.
  const patched = model.updateClip(project, "m", () => ({ duration: 5 }));
  clip = model.locateClip(patched, "m")!.clip;
  assert.deepEqual([clip.duration, clip.sourceSpan, clip.freeze], [5, 3, 2]);
  // Patches without `duration` never disturb the span/freeze pair.
  const volumeOnly = model.updateClip(project, "m", { volume: 0.5 });
  clip = model.locateClip(volumeOnly, "m")!.clip;
  assert.deepEqual([clip.duration, clip.sourceSpan, clip.freeze], [4, 3, 1]);
  // Dragging the out-point to the same 4 s gives the identical clip range.
  const trimmed = model.locateClip(model.trimClip(project, "m", "end", 4), "m")!.clip;
  assert.deepEqual([trimmed.duration, trimmed.sourceSpan, trimmed.freeze], [4, 3, 1]);
  // Clearing freeze on the shortened clip no longer jumps its duration back out.
  const cleared = model.locateClip(model.setClipFreeze(project, "m", 0), "m")!.clip;
  assert.equal(cleared.duration, 3);
});

test("E3: media duration edits cannot outlive the capped tail freeze", () => {
  const videoAsset = {
    id: "cap-video",
    name: "cap.mp4",
    kind: "video" as const,
    path: "/cap.mp4",
    durationSec: 10,
    width: 1920,
    height: 1080,
    fps: 30,
    hasAudio: true,
    sizeBytes: 10,
  };
  let project = model.createBlankProject("freeze-cap");
  project.assets = [videoAsset];
  const videoTrack = project.tracks.find((track) => track.kind === "video")!;
  project = model.addClip(
    project,
    videoTrack.id,
    model.mediaClipFromAsset(videoAsset, "video", 0, "cap"),
  );

  const consistent = (candidate: StudioClip) => {
    const base = candidate.sourceSpan / candidate.speed;
    assert.ok(Math.abs(candidate.duration - (base + candidate.freeze)) < 1e-6);
    assert.ok(candidate.freeze <= model.MAX_FREEZE + 1e-9);
  };

  // Dragging the out-point far past the source caps at source + 10 s freeze,
  // instead of leaving duration 25 s with freeze clamped to 10 s.
  project = model.trimClip(project, "cap", "end", 25);
  let clip = model.locateClip(project, "cap")!.clip;
  assert.deepEqual([clip.duration, clip.sourceSpan, clip.freeze], [20, 10, 10]);
  consistent(clip);

  // The inspector duration field goes through the same cap.
  clip = model.locateClip(model.updateClip(project, "cap", { duration: 25 }), "cap")!.clip;
  assert.deepEqual([clip.duration, clip.sourceSpan, clip.freeze], [20, 10, 10]);
  consistent(clip);

  // Speed keeps the cap tied to the real playable span (10 s / 2x + 10 s).
  let fast = model.changeClipSpeed(project, "cap", 2);
  fast = model.trimClip(fast, "cap", "end", 25);
  clip = model.locateClip(fast, "cap")!.clip;
  assert.deepEqual([clip.duration, clip.sourceSpan, clip.freeze], [15, 10, 10]);
  consistent(clip);

  // A stale persisted row is repaired and stays idempotent on the next load.
  const raw = model.cloneProject(project);
  const rawClip = model.locateClip(raw, "cap")!.clip;
  rawClip.duration = 25;
  rawClip.sourceSpan = 10;
  rawClip.freeze = 20;
  const repaired = model.normalizeProject(raw);
  clip = model.locateClip(repaired, "cap")!.clip;
  assert.deepEqual([clip.duration, clip.sourceSpan, clip.freeze], [20, 10, 10]);
  assert.equal(
    JSON.stringify(model.normalizeProject(model.cloneProject(repaired))),
    JSON.stringify(repaired),
  );

  // Audio shares the invariant; text clips are intentionally not capped by a
  // media freeze hold.
  const audioAsset: StudioAsset = {
    ...videoAsset,
    id: "cap-audio",
    name: "cap.wav",
    kind: "audio",
    path: "/cap.wav",
    width: 0,
    height: 0,
    fps: 0,
  };
  const audioTrack = project.tracks.find((track) => track.kind === "audio")!;
  let audioProject = model.addClip(
    project,
    audioTrack.id,
    model.mediaClipFromAsset(audioAsset, "audio", 0, "acap"),
  );
  audioProject = model.trimClip(audioProject, "acap", "end", 25);
  clip = model.locateClip(audioProject, "acap")!.clip;
  assert.deepEqual([clip.duration, clip.sourceSpan, clip.freeze], [20, 10, 10]);

  let textProject = model.createBlankProject("freeze-text");
  textProject = model.addTrack(textProject, "text");
  const textTrack = textProject.tracks.find((track) => track.kind === "text")!;
  const textClip = model.makeTextClip(0, "caption");
  textProject = model.addClip(textProject, textTrack.id, textClip);
  textProject = model.trimClip(textProject, textClip.id, "end", 25);
  assert.equal(model.locateClip(textProject, textClip.id)!.clip.duration, 25);

  assert.ok(inspector.includes("max={MAX_FREEZE}"));
  assert.ok(inspector.includes("max={durationMax}"));
  assert.ok(timeline.includes("current.maxDuration"));
});

test("E3: a click without dragging leaves no undo step or dirty mutation", () => {
  let project = model.createBlankProject("noop-drag");
  const trackId = project.tracks[0].id;
  project = model.addClip(project, trackId, model.blankClip({ id: "c1", start: 2, duration: 3 }));
  const before = project;

  // Pointer-down/up on a clip calls moveClip with the unchanged start and track.
  assert.equal(model.moveClip(project, "c1", 2), before, "a zero-distance move must return the same project");
  assert.equal(model.moveClip(project, "c1", 2, trackId), before);
  // Dragging a trim handle back to where it started is also a no-op.
  assert.equal(model.trimClip(project, "c1", "start", 2), before);
  assert.equal(model.trimClip(project, "c1", "end", 5), before);

  // Real edits still return a fresh project with a new updatedAt.
  const moved = model.moveClip(project, "c1", 2.5);
  assert.notEqual(moved, before);
  assert.equal(model.locateClip(moved, "c1")!.clip.start, 2.5);
  const trimmed = model.trimClip(project, "c1", "end", 4);
  assert.notEqual(trimmed, before);
  assert.equal(model.locateClip(trimmed, "c1")!.clip.duration, 2);
  // Moving a clip onto another track at the same time is still a real edit.
  project = model.addClip(project, project.tracks[1]?.id ?? model.addTrack(project, "overlay").tracks[0].id, model.blankClip({ id: "c2", start: 2, duration: 1 }));
  const otherTrack = project.tracks.find((tr) => tr.id !== trackId)!.id;
  const movedTrack = model.moveClip(project, "c1", 2, otherTrack);
  assert.notEqual(movedTrack, project);
  assert.equal(model.locateClip(movedTrack, "c1")!.track.id, otherTrack);

  // The screen handlers skip mutate() (and dirty/autosave) on an identity return.
  assert.ok(clipStudio.includes("const next = moveClip(current, clipId, start, toTrackId);"));
  assert.ok(clipStudio.includes("const next = trimClip(current, clipId, edge, time);"));
  assert.equal(clipStudio.split("if (next === current) return;").length - 1, 2);
});

test("E3: pointercancel aborts a clip drag/trim instead of committing transient geometry", () => {
  const beginDrag = timeline.slice(
    timeline.indexOf("const beginDrag = useCallback("),
    timeline.indexOf("const handleDropAsset"),
  );
  assert.ok(beginDrag.length > 0, "beginDrag source slice missing");
  const finishDrag = beginDrag.slice(
    beginDrag.indexOf("const finishDrag = (commit: boolean) => {"),
    beginDrag.indexOf("const onUp = () => finishDrag(true);"),
  );
  assert.ok(finishDrag.length > 0, "drag completion must take an explicit commit flag");

  // Cancellation still removes every window listener and clears the transient
  // drag state so a stray move cannot resume the gesture.
  assert.match(finishDrag, /window\.removeEventListener\("pointermove", onMove\);/);
  assert.match(finishDrag, /window\.removeEventListener\("pointerup", onUp\);/);
  assert.match(finishDrag, /window\.removeEventListener\("pointercancel", onCancel\);/);
  assert.match(finishDrag, /setDrag\(null\);/);
  assert.match(finishDrag, /dragRef\.current = null;/);

  // Only pointerup commits. The commit gate precedes every onMoveClip/onTrimClip
  // call, so pointercancel cannot dirty history with the last transient frame.
  const commitGate = finishDrag.indexOf("if (!commit || !final) return;");
  assert.ok(commitGate > 0, "finishDrag must gate mutations on commit");
  assert.ok(finishDrag.indexOf("setDrag(null);") < commitGate);
  assert.ok(finishDrag.indexOf("dragRef.current = null;") < commitGate);
  const moveCommit = finishDrag.indexOf("callbacks.onMoveClip(");
  const trimStartCommit = finishDrag.indexOf('callbacks.onTrimClip(final.clipId, "start"');
  const trimEndCommit = finishDrag.indexOf('callbacks.onTrimClip(final.clipId, "end"');
  assert.ok(
    moveCommit > commitGate && trimStartCommit > commitGate && trimEndCommit > commitGate,
    "clip mutations must only run after the commit gate",
  );

  assert.match(beginDrag, /const onUp = \(\) => finishDrag\(true\);/);
  assert.match(beginDrag, /const onCancel = \(\) => finishDrag\(false\);/);
  assert.ok(beginDrag.includes('window.addEventListener("pointerup", onUp);'));
  assert.ok(beginDrag.includes('window.addEventListener("pointercancel", onCancel);'));
  assert.ok(!beginDrag.includes('window.addEventListener("pointercancel", onUp);'));
});

test("E3: inspector track selector keeps a locked current track instead of going blank", () => {
  let project = model.createBlankProject("locked-track-picker");
  const video = project.tracks.find((track) => track.kind === "video")!;
  const audio = project.tracks.find((track) => track.kind === "audio")!;
  project = model.addClip(project, video.id, model.blankClip({ id: "locked-pick", start: 1, duration: 2 }));
  project = model.addTrack(project, "overlay");
  const overlay = project.tracks.find((track) => track.kind === "overlay")!;
  project = model.addTrack(project, "overlay", "Locked overlay");
  const lockedOverlay = project.tracks.find((track) => track.kind === "overlay" && track.id !== overlay.id)!;
  project = model.updateTrack(project, video.id, { locked: true });
  project = model.updateTrack(project, lockedOverlay.id, { locked: true });

  const options = model.trackMoveOptions(project, "locked-pick");
  const ids = options.map((track) => track.id);
  // The <select value={track.id}> must always have a matching option, even
  // when the clip lives on a locked track that cannot be a move target.
  assert.ok(ids.includes(video.id), "the locked current track must remain in the picker");
  assert.ok(ids.includes(overlay.id), "an unlocked compatible track is still offered");
  assert.ok(!ids.includes(lockedOverlay.id), "another locked track is not a destination");
  assert.ok(!ids.includes(audio.id), "incompatible track kinds are excluded");
  // A locked source track remains read-only for every destination.
  assert.equal(model.moveClip(project, "locked-pick", 3, overlay.id), project);
  assert.equal(model.trackMoveOptions(project, "missing-clip").length, 0);
  assert.ok(inspector.includes("trackMoveOptions(project, clip.id)"));
  assert.ok(inspector.includes("disabled={track.locked}"));
});

test("E3: magnetic snap, ripple delete, auto crossfade and markers", () => {
  let project = model.createBlankProject("vegas");
  assert.equal(project.snap, true);
  assert.equal(project.autoCrossfade, true);
  const trackId = project.tracks[0].id;
  const first = model.blankClip({ id: "first", start: 0, duration: 4 });
  const second = model.blankClip({ id: "second", start: 6, duration: 3 });
  project = model.addClip(project, trackId, first);
  project = model.addClip(project, trackId, second);
  project = model.addMarker(project, 8, "kill", "kill");
  assert.equal(project.markers.length, 1);

  // magnetic snap: 5.97 -> 6.0 edge; 7.97 -> 8.0 marker; far away is untouched
  assert.deepEqual(
    { ...model.snapTime(project, 5.97, 0.1), dist: undefined },
    { time: 6, snapped: true, guide: 6, dist: undefined },
  );
  const markerSnap = model.snapTime(project, 7.97, 0.1);
  assert.equal(markerSnap.snapped, true);
  assert.equal(markerSnap.time, 8);
  assert.equal(model.snapTime(project, 5.5, 0.1).snapped, false);

  // ripple delete closes the gap on the same track.
  const afterRipple = model.rippleDeleteClip(project, "second");
  assert.equal(model.locateClip(afterRipple, "second"), null);
  const afterRemove = model.rippleDeleteClip(project, "first");
  const moved = model.locateClip(afterRemove, "second")!.clip;
  assert.equal(moved.start, 2, "clip after removed clip should ripple by 4s");

  // auto crossfade: overlapping clips fade in/out via transitionAlpha.
  let xfade = model.createBlankProject("xfade");
  const tid = xfade.tracks[0].id;
  const a = model.blankClip({ id: "a", start: 0, duration: 4, crossfade: 0.5 });
  const b = model.blankClip({ id: "b", start: 3.5, duration: 4, crossfade: 0.5 });
  xfade = model.addClip(xfade, tid, a);
  xfade = model.addClip(xfade, tid, b);
  const bClip = model.locateClip(xfade, "b")!.clip;
  const siblings = xfade.tracks[0].clips;
  assert.equal(model.transitionAlpha(bClip, siblings, 0), 0);
  assert.ok(Math.abs(model.transitionAlpha(bClip, siblings, 0.25) - 0.5) < 1e-6);
  assert.ok(model.transitionAlpha(bClip, siblings, 2) > 0.9);
  // one-click transition preset arms fade-out even without explicit crossfade
  xfade = model.applyOneClickEffect(xfade, "b", { type: "transition", preset: "fade" });
  const withTransition = model.locateClip(xfade, "b")!.clip;
  assert.equal(withTransition.transition, "fade");
  assert.ok(model.transitionAlpha(withTransition, siblings, withTransition.duration - 0.01) < 0.1);
});

test("E3: magnetic snap rejects non-finite candidates, thresholds and playheads", () => {
  let project = model.createBlankProject("snap-guard");
  const trackId = project.tracks[0].id;
  project = model.addClip(project, trackId, model.blankClip({ id: "a", start: 0, duration: 4 }));
  project = model.addClip(project, trackId, model.blankClip({ id: "b", start: 6, duration: 3 }));
  project = model.addMarker(project, 8, "kill", "kill");

  // Pointer/zoom math can hand back NaN or ±Infinity; the snapped time must stay finite.
  for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
    assert.deepEqual(model.snapTime(project, bad, 0.1, bad), { time: 0, snapped: false, guide: null });
  }
  // 8 / pps reads Infinity when pps reads 0 — that must disable snap, not match every edge.
  assert.deepEqual(model.snapTime(project, 5.5, Number.POSITIVE_INFINITY), { time: 5.5, snapped: false, guide: null });
  assert.deepEqual(model.snapTime(project, 5.5, Number.NaN), { time: 5.5, snapped: false, guide: null });
  // A non-finite playhead never becomes a snap target; a finite one still does.
  const nanHead = model.snapCandidates(project, Number.NaN);
  assert.ok(nanHead.every((c) => Number.isFinite(c.time)));
  assert.ok(!nanHead.some((c) => c.kind === "playhead"));
  assert.ok(model.snapCandidates(project, 3).some((c) => c.kind === "playhead" && c.time === 3));
  // Un-normalized NaN clip edges and marker times stay out of the candidate list.
  const dirty = {
    ...project,
    tracks: [
      {
        ...project.tracks[0],
        clips: [{ ...project.tracks[0].clips[0], start: Number.NaN, duration: Number.NaN }],
      },
    ],
    markers: [{ ...project.markers[0], time: Number.NaN }],
  };
  assert.deepEqual(model.snapCandidates(dirty, Number.NaN), [{ time: 0, kind: "zero" }]);
  // Finite magnetic snapping is unchanged.
  assert.deepEqual(
    { ...model.snapTime(project, 5.97, 0.1), dist: undefined },
    { time: 6, snapped: true, guide: 6, dist: undefined },
  );
});

test("E3: the playhead scrubs over the visible lane instead of stopping at the last clip", () => {
  const blank = model.createBlankProject("seek-range");
  assert.equal(model.projectDuration(blank), 0);
  assert.equal(model.timelineLength(blank), 12);
  assert.equal(model.clampPlayhead(blank, 8), 8, "an empty project must still scrub to place a caption");
  assert.equal(model.clampPlayhead(blank, 11.5), 11.5);
  assert.equal(model.clampPlayhead(blank, 999), 12);
  assert.equal(model.clampPlayhead(blank, -4), 0);
  assert.equal(model.clampPlayhead(blank, Number.NaN), 0);

  let short = model.createBlankProject("seek-short");
  short = model.addClip(short, short.tracks[0].id, model.blankClip({ id: "only", start: 0, duration: 4 }));
  assert.equal(model.projectDuration(short), 4, "playback still stops at the content end");
  assert.equal(model.clampPlayhead(short, 7.5), 7.5, "a marker/caption can be placed after the last clip");
  assert.equal(model.clampPlayhead(short, 50), 12);
  assert.equal(model.makeTextClip(model.clampPlayhead(short, 7.5)).start, 7.5);
  assert.ok(clipStudio.includes("clampPlayhead(projectRef.current, time)"));
});

test("E3: transport stops in place when playback starts past the content end", () => {
  assert.deepEqual(model.advancePlayhead(0.5, 0.05, 1, 4), { time: 0.55, playing: true });
  assert.deepEqual(model.advancePlayhead(3.98, 0.05, 1, 4), { time: 4, playing: false });
  // Scrubbing can park the playhead past the last clip; pressing L there must
  // not teleport it back to the content end.
  assert.deepEqual(model.advancePlayhead(8, 0.05, 1, 4), { time: 8, playing: false });
  assert.deepEqual(model.advancePlayhead(8, 0.05, -1, 4), { time: 7.95, playing: true });
  assert.deepEqual(model.advancePlayhead(0.02, 0.05, -1, 4), { time: 0, playing: false });
  // Oversized frame gaps stay capped at 0.1 s and non-finite input is safe.
  assert.deepEqual(model.advancePlayhead(1, 5, 1, 4), { time: 1.1, playing: true });
  assert.deepEqual(model.advancePlayhead(Number.NaN, 0.05, 1, 4), { time: 0.05, playing: true });
  assert.ok(clipStudio.includes("advancePlayhead(playheadRef.current, dt, rate, total)"));
});

test("E3: preview alpha honors explicit fades and matches render max semantics", () => {
  const clip = model.blankClip({ id: "fade", start: 0, duration: 4, fadeIn: 1, fadeOut: 2 });
  const siblings = [clip];
  assert.equal(model.transformAt(clip, 0, siblings).opacity, 0);
  assert.ok(Math.abs(model.transformAt(clip, 0.5, siblings).opacity - 0.5) < 1e-6);
  assert.equal(model.transformAt(clip, 1, siblings).opacity, 1);
  assert.equal(model.transformAt(clip, 2, siblings).opacity, 1);
  assert.ok(Math.abs(model.transformAt(clip, 2.5, siblings).opacity - 0.75) < 1e-6);
  assert.ok(Math.abs(model.transformAt(clip, 3, siblings).opacity - 0.5) < 1e-6);

  // Rust clip_fades(): max(fadeOut, crossfade, transitionDuration) when a transition is armed.
  const mixed = model.blankClip({
    id: "mixed",
    start: 0,
    duration: 4,
    fadeOut: 0.5,
    crossfade: 1,
    transition: "fade",
    transitionDuration: 1.5,
  });
  const mixedSiblings = [mixed, model.blankClip({ id: "next", start: 3, duration: 2 })];
  assert.ok(Math.abs(model.transitionAlpha(mixed, mixedSiblings, 3) - 2 / 3) < 1e-6);

  // Explicit fade-in is maxed with the overlap from the previous clip's crossfade.
  const prev = model.blankClip({ id: "prev", start: 0, duration: 3, crossfade: 0.8 });
  const cur = model.blankClip({ id: "cur", start: 2.5, duration: 2, fadeIn: 0.2 });
  const overlapSiblings = [prev, cur];
  assert.ok(Math.abs(model.transitionAlpha(cur, overlapSiblings, 0.25) - 0.5) < 1e-6);

  // A fading full-frame layer is not opaque, so occlusion culling must retain lower layers.
  let project = model.createBlankProject("fade-cull");
  project = model.addTrack(project, "video");
  const videos = project.tracks.filter((track) => track.kind === "video");
  project = model.addClip(project, videos[1].id, model.blankClip({ id: "lower-fade", start: 0, duration: 5 }));
  project = model.addClip(project, videos[0].id, model.blankClip({ id: "upper-fade", start: 0, duration: 5 }));
  project = model.updateClip(project, "upper-fade", { fadeIn: 1 });
  assert.deepEqual(
    model.visiblePreviewClipsAt(project, 0.5, {}, {}).map((item) => item.clip.id),
    ["lower-fade", "upper-fade"],
  );
  assert.deepEqual(
    model.visiblePreviewClipsAt(project, 1.5, {}, {}).map((item) => item.clip.id),
    ["upper-fade"],
  );

  // The memoized preview path must not early-return while an opacity fade is running.
  assert.ok(preview.includes("clip.fadeIn <= 0"));
  assert.ok(preview.includes("clip.fadeOut <= 0"));
});

test("E3: chroma key preview masks keyed pixels instead of only showing a badge", () => {
  assert.ok(preview.includes("chromaKeyMatrix(clip.chromaKey.color)"));
  assert.ok(preview.includes("chromaKeyRamp(clip.chromaKey.similarity, clip.chromaKey.blend)"));
  assert.ok(preview.includes("<ChromaKeyFilter id={chromaFilter} matrix={chromaMatrix} ramp={chromaRamp} />"));
  assert.ok(preview.includes('colorInterpolationFilters="sRGB"'));
  assert.ok(preview.includes('result="squared"'));
  assert.ok(preview.includes('result="distanceSq"'));
  assert.ok(preview.includes('exponent="0.5"'));
  assert.ok(preview.includes('<feGaussianBlur in="distance" stdDeviation="1" result="average" />'));
  assert.ok(preview.includes("CHROMA_SQUARE_TABLE"));
  assert.ok(preview.includes('slope={ramp.slope}'));
  assert.ok(preview.includes('operator="in"'));
  assert.ok(preview.includes('const chromaActive = clip.chromaKey.enabled && (clip.kind === "media" || clip.kind === "image");'));
  assert.ok(preview.includes("filter: chromaFilter ? `url(#${chromaFilter})` : undefined"));
  assert.ok(preview.includes("style={mediaStyle}"));
  // Both chroma controls are editable and keep the export's similarity/blend pair.
  assert.ok(inspector.includes('t("studio.similarity")'));
  assert.ok(inspector.includes('t("studio.chromaBlend")'));
  assert.ok(inspector.includes("chromaKey: { ...clip.chromaKey, blend: v }"));
  // The blurred background copy stays unkeyed, matching the Rust split.
  const bgStart = preview.indexOf("clip.backgroundBlur");
  assert.ok(bgStart >= 0);
  const bgBlock = preview.slice(bgStart, bgStart + 900);
  assert.ok(!bgBlock.includes("mediaStyle"));
  assert.ok(studioCss.includes(".studio-key-badge"));
});

test("E3: chroma key preview matches FFmpeg limited-range Euclidean keying", () => {
  assert.deepEqual(chroma.ffmpegChromaKeyUV("#00FF00"), [44, 21]);
  assert.deepEqual(chroma.ffmpegChromaKeyUV("#0000FF"), [255, 107]);
  const matrix = chroma.chromaKeyMatrix("#00FF00").split(/\s+/).map(Number);
  const apply = (rgb: [number, number, number]) => {
    const c = rgb.map((v) => v / 255);
    return [0, 5].map((row) =>
      Math.min(1, Math.max(0, matrix[row] * c[0] + matrix[row + 1] * c[1] + matrix[row + 2] * c[2] + matrix[row + 3] + matrix[row + 4])),
    );
  };
  // Matrix encodes 0.5 + dU/2 and 0.5 + dV/2 using limited-range coefficients.
  const green = apply([0, 255, 0]);
  assert.ok(Math.abs(green[0] - 0.51920965) < 1e-6);
  assert.ok(Math.abs(green[1] - 0.5259098) < 1e-6);
  const yellow = apply([255, 255, 0]);
  assert.ok(Math.abs(yellow[0] - 0.445098) < 1e-6);
  assert.ok(Math.abs(yellow[1] - 0.7455176) < 1e-6);
  // Table maps encoded x -> 0.5 * (2x - 1)^2, so the sum is distance^2.
  const square = chroma.CHROMA_SQUARE_TABLE.split(" ").map(Number);
  assert.equal(square.length, 129);
  assert.ok(Math.abs(square[0] - 0.5) < 1e-6);
  assert.ok(Math.abs(square[64]) < 1e-6);
  assert.ok(Math.abs(square[128] - 0.5) < 1e-6);
  const at = (x: number) => {
    const p = x * 128, i = Math.floor(p), f = p - i;
    return square[i] * (1 - f) + square[Math.min(128, i + 1)] * f;
  };
  const diff = (enc: number[]) => Math.sqrt(at(enc[0]) + at(enc[1]));
  assert.ok(Math.abs(diff(yellow) - Math.hypot(28 / 255, 125.214 / 255) / Math.SQRT2) < 0.002);
  assert.ok(Math.abs(diff(green) - Math.hypot(0.0384193, 0.0518196) / Math.SQRT2) < 0.002);
  assert.deepEqual(chroma.chromaKeyRamp(0.28, 0.08), { slope: "12.5000000", intercept: "-3.5000000" });
  assert.deepEqual(chroma.chromaKeyRamp(2, 0), { slope: "10000.0000000", intercept: "-8000.0000000" });
});

test("E3: persisted chroma-key settings are normalized before the preview filter", () => {
  const project = model.createBlankProject("chroma-guard");
  const trackId = project.tracks[0].id;
  const clip = model.blankClip({
    id: "keyed",
    start: 0,
    duration: 4,
    chromaKey: { enabled: true, color: "#0f0", similarity: Number.NaN, blend: Number.POSITIVE_INFINITY },
  });
  const withClip = model.addClip(project, trackId, clip);
  const normalized = model.locateClip(withClip, "keyed")!.clip;
  assert.deepEqual(normalized.chromaKey, {
    enabled: true,
    color: "#00FF00",
    similarity: 0.25,
    blend: 1,
  });
  const ramp = chroma.chromaKeyRamp(normalized.chromaKey.similarity, normalized.chromaKey.blend);
  assert.ok(!ramp.slope.includes("NaN") && !ramp.intercept.includes("NaN"));

  // Missing/garbage chroma blocks from older or hand-edited project JSON.
  const dirty = model.cloneProject(withClip);
  const dirtyClip = model.locateClip(dirty, "keyed")!.clip;
  delete (dirtyClip as unknown as Record<string, unknown>).chromaKey;
  const repaired = model.locateClip(model.normalizeProject(dirty), "keyed")!.clip;
  assert.deepEqual(repaired.chromaKey, { enabled: false, color: "#00FF00", similarity: 0.25, blend: 0.12 });
  const outOfRange = model.normalizeProject({
    ...dirty,
    tracks: dirty.tracks.map((t) => ({
      ...t,
      clips: t.clips.map((c) => ({
        ...c,
        chromaKey: { enabled: true, color: "not-a-color", similarity: 9, blend: -4 },
      })),
    })),
  });
  assert.deepEqual(model.locateClip(outOfRange, "keyed")!.clip.chromaKey, {
    enabled: true,
    color: "#00FF00",
    similarity: 0.8,
    blend: 0,
  });

  // The key math itself never emits NaN into SVG feComponentTransfer attributes,
  // and CSS shorthand keys expand to the 6-digit hex both renderers expect.
  assert.deepEqual(chroma.chromaKeyRamp(Number.NaN, Number.NaN), { slope: "8.3333333", intercept: "-2.0833333" });
  assert.deepEqual(chroma.chromaKeyRamp(Number.POSITIVE_INFINITY, 0), { slope: "10000.0000000", intercept: "-8000.0000000" });
  assert.deepEqual(chroma.ffmpegChromaKeyUV("#0f0"), chroma.ffmpegChromaKeyUV("#00FF00"));
  assert.equal(chroma.normalizeChromaColor("#0f0"), "#00FF00");
  assert.equal(chroma.normalizeChromaColor("#abc"), "#AABBCC");
  assert.equal(chroma.normalizeChromaColor("bogus"), "#00FF00");
});

test("E3: legacy partial chroma-key blocks adopt the native FFmpeg defaults", () => {
  // Rust's StudioChromaKey::default() fills absent similarity/blend with
  // 0.25/0.12. The TS decoder must produce the same pair for a legacy file
  // that only persisted enabled/color, otherwise the same document previews
  // and exports a different keyed alpha depending on which core decoded it.
  const base = model.createBlankProject("chroma-legacy-defaults");
  const clip = model.blankClip({
    id: "legacy-chroma",
    kind: "image",
    start: 0,
    duration: 1,
    chromaKey: { enabled: true, color: "#00FF00", similarity: 0.25, blend: 0.12 },
  });
  const withClip = model.addClip(base, base.tracks[0].id, clip);
  const raw = model.cloneProject(withClip) as unknown as {
    tracks: Array<{ clips: Array<Record<string, unknown>> }>;
  };
  const rawKey = raw.tracks[0].clips[0].chromaKey as Record<string, unknown>;
  delete rawKey.similarity;
  delete rawKey.blend;
  const decoded = projectFile.decodeProjectValue(raw);
  assert.equal(decoded.ok, true);
  if (!decoded.ok) return;
  assert.deepEqual(decoded.project.tracks[0].clips[0].chromaKey, {
    enabled: true,
    color: "#00FF00",
    similarity: 0.25,
    blend: 0.12,
  });

  const missing = model.cloneProject(withClip) as unknown as {
    tracks: Array<{ clips: Array<Record<string, unknown>> }>;
  };
  delete missing.tracks[0].clips[0].chromaKey;
  const missingDecoded = projectFile.decodeProjectValue(missing);
  assert.equal(missingDecoded.ok, true);
  if (!missingDecoded.ok) return;
  assert.deepEqual(missingDecoded.project.tracks[0].clips[0].chromaKey, {
    enabled: false,
    color: "#00FF00",
    similarity: 0.25,
    blend: 0.12,
  });

  // New clips and the SVG math fallback share the canonical pair too.
  assert.deepEqual(model.blankClip().chromaKey, {
    enabled: false,
    color: "#00FF00",
    similarity: 0.25,
    blend: 0.12,
  });
  assert.deepEqual(
    chroma.chromaKeyRamp(Number.NaN, Number.NaN),
    chroma.chromaKeyRamp(0.25, 0.12),
  );
});

test("E3: shorts background blur mirrors media transport and clip fades", () => {
  const clip = model.blankClip({
    id: "blur-fade",
    start: 0,
    duration: 4,
    fadeIn: 0.8,
    fadeOut: 1.6,
    backgroundBlur: true,
  });
  const siblings = [clip];
  assert.ok(Math.abs(model.transitionAlpha(clip, siblings, 0.4) - 0.5) < 1e-6);
  assert.ok(Math.abs(0.82 * model.transitionAlpha(clip, siblings, 0.4) - 0.41) < 1e-6);
  assert.ok(Math.abs(0.82 * model.transitionAlpha(clip, siblings, 3.2) - 0.41) < 1e-6);

  // The blurred copy is a separate export layer: it fades with clip_fades(),
  // but stays independent of foreground transforms and keyframed opacity.
  assert.ok(preview.includes("const bgOpacity = 0.82 * transitionAlpha(clip, siblings, localTime);"));
  assert.ok(preview.includes("style={{ opacity: bgOpacity }}"));
  assert.doesNotMatch(studioCss, /\.studio-layer-bg \{[^}]*opacity:/);
  // Preview blur radius is normalized to the stage short side (24px at 1080px)
  // and the bleed box (inset -8% = 1.16x zoom) matches the Rust cover crop.
  assert.ok(studioCss.includes("filter: blur(calc(0.0185185 * min(100cqw, calc(100cqw / var(--stage-ratio, 1.7777778))))) saturate(1.15);"));
  assert.doesNotMatch(studioCss, /\.studio-layer-bg \{[^}]*transform:/);
  // Multi-layer stacking: bg/fg pairs must interleave in DOM order like the
  // Rust per-clip overlays, not collapse into separate z-index bands.
  assert.doesNotMatch(studioCss, /\.studio-layer-bg \{[^}]*z-index:/);
  assert.doesNotMatch(studioCss, /\.studio-preview-layer \{[^}]*z-index:/);
  assert.ok(preview.indexOf('className="studio-layer-bg"') < preview.indexOf('className={`studio-preview-layer'));
  assert.ok(studioRs.includes("const BG_BLUR_ZOOM: f64 = 1.16;"));
  assert.ok(studioRs.includes("const BG_BLUR_RADIUS_AT_1080: f64 = 24.0;"));
  assert.ok(studioRs.includes("boxblur={}:2,eq=saturation=1.15,format=rgba,colorchannelmixer=aa=0.8200"));
  assert.ok(studioRs.includes("self.width.min(self.height) as f64"));
  assert.ok(!studioRs.includes("eq=brightness=-0.10:saturation=1.06"));

  // The background <video> mounts independently of aspect whenever blur is on,
  // so the effect must retrigger and seek/rate-sync it alongside foreground.
  assert.ok(preview.includes("[clip.backgroundBlur, clip.kind, mediaRate, reverse, shouldPlay, target, url]"));
  assert.doesNotMatch(preview, /shorts\s*&&\s*clip\.backgroundBlur/);
  assert.ok(preview.includes("if (bgVideo.current) syncVideo(bgVideo.current);"));
  assert.ok(preview.includes("onLoadedMetadata={(event) => syncVideo(event.currentTarget)}"));
  assert.match(preview, /el\.playbackRate = decision\.playbackRate/);
  assert.equal(previewSync.PREVIEW_VIDEO_AUDIO_SEEK_TOLERANCE, 0.12);
  assert.equal(previewSync.PREVIEW_VIDEO_SILENT_SYNC_TOLERANCE, 0.18);
  assert.equal(previewSync.PREVIEW_PAUSED_SYNC_TOLERANCE, 0.002);
  assert.ok(preview.includes("previewVideoSyncDecision({"));
  assert.ok(!preview.includes("muted loop playsInline"));
});

test("E3: background blur preview layer follows clip.backgroundBlur on 16:9 too", () => {
  // Rust `build_media_layer()` applies `clip.background_blur` on every canvas,
  // not only 9:16: `background_blur_normalizes_zoom_and_radius_to_canvas`
  // locks the 16:9 1280x720 case and `presetToRenderRequest()` keeps an
  // explicit blur when exporting with a 16:9 preset. The preview wrapped
  // `.studio-layer-bg` in `shorts &&`, so a 16:9 project showed the BLUR badge
  // and sharp pillarbox bars while FFmpeg exported blurred bars.
  const lines = preview.split("\n");
  const layerLine = lines.findIndex((line) => line.includes('className="studio-layer-bg"'));
  assert.ok(layerLine > 0, "preview must render .studio-layer-bg");
  const layerCondition = lines.slice(Math.max(0, layerLine - 3), layerLine).join("\n");
  assert.ok(layerCondition.includes("clip.backgroundBlur"), "the blur layer must key off clip.backgroundBlur");
  assert.ok(!/\bshorts\b/.test(layerCondition), "the blur layer must not be gated on the 9:16 aspect");
  assert.ok(!preview.includes("shorts && clip.backgroundBlur"));
  // The preview geometry is already canvas-relative at both aspects: the CSS
  // normalizes the radius to the stage short side via --stage-ratio.
  assert.ok(studioCss.includes("var(--stage-ratio, 1.7777778)"));
  assert.ok(studioCss.includes("0.0185185 * min(100cqw"));
  assert.ok(preview.includes('"--stage-ratio": shorts ? "0.5625" : "1.7777778"'));
  // Export contract the preview has to mirror.
  assert.ok(studioRs.includes("let raw_label = if clip.background_blur {"));
  assert.ok(studioRs.includes("(1280, 720, 16, 1485, 835)"));
  let project = model.createProjectFromClip({ id: "clip", path: "/media/clip.mp4", durationSec: 10 });
  const clipId = project.tracks.flatMap((track) => track.clips)[0].id;
  project = model.updateClip(project, clipId, { backgroundBlur: true });
  const req = model.presetToRenderRequest(project, "youtube-1080p60");
  assert.equal(req.project.aspect, "16:9");
  assert.deepEqual([req.width, req.height], [1920, 1080]);
  assert.equal(
    req.project.tracks.flatMap((track) => track.clips).filter((clip) => clip.backgroundBlur).length,
    1,
    "a 16:9 preset render copy keeps the clip's explicit background blur",
  );
});

test("E3: fade controls are available for every visual clip kind", () => {
  const visualClips = [
    model.blankClip({ id: "image-fade", kind: "image", duration: 5, fadeIn: 0.8, fadeOut: 0.8 }),
    { ...model.makeTextClip(0, "Caption fade"), fadeIn: 0.8, fadeOut: 0.8 },
    { ...model.makeStickerClip(0, "♥"), fadeIn: 0.8, fadeOut: 0.8 },
  ];
  for (const clip of visualClips) {
    const siblings = [clip];
    assert.equal(model.transformAt(clip, 0, siblings).opacity, 0);
    assert.ok(Math.abs(model.transformAt(clip, 0.4, siblings).opacity - 0.5) < 1e-6);
    assert.equal(model.transformAt(clip, 1, siblings).opacity, 1);
    assert.ok(Math.abs(model.transformAt(clip, clip.duration - 0.4, siblings).opacity - 0.5) < 1e-6);
    assert.equal(model.transformAt(clip, clip.duration, siblings).opacity, 0);
  }

  // Fade is one shared clip property: expose a single section in Effects for
  // media, image, text, sticker and audio instead of hiding it behind Audio.
  const effectsStart = inspector.indexOf('{tab === "effects"');
  const audioStart = inspector.indexOf('{tab === "audio"');
  const graphicStart = inspector.indexOf('{tab === "graphic"');
  assert.ok(effectsStart >= 0 && audioStart > effectsStart && graphicStart > audioStart);
  const effectsTab = inspector.slice(effectsStart, audioStart);
  const audioTab = inspector.slice(audioStart, graphicStart);
  assert.ok(effectsTab.includes('title={t("studio.fade")}'));
  assert.equal((effectsTab.match(/label=\{t\("studio\.fadeIn"\)\}/g) || []).length, 1);
  assert.equal((effectsTab.match(/label=\{t\("studio\.fadeOut"\)\}/g) || []).length, 1);
  assert.ok(!audioTab.includes("studio.fadeIn"));
  assert.ok(!audioTab.includes("studio.fadeOut"));
});

test("E3: shuttle rate multiplies with clip speed up to the browser 16x ceiling", () => {
  assert.equal(model.previewMediaRate(1, 1), 1);
  assert.equal(model.previewMediaRate(1, 2), 2);
  assert.equal(model.previewMediaRate(1, 4), 4);
  assert.equal(model.previewMediaRate(2, 4), 8);
  assert.equal(model.previewMediaRate(4, 4), 16);
  assert.equal(model.previewMediaRate(0.25, -4), 1);
  assert.equal(model.previewMediaRate(4, 0), 0.25);
  assert.equal(model.previewMediaRate(4, -4), 16);
  assert.ok(preview.includes("const mediaRate = previewMediaRate(clip.speed, playbackRate);"));
  assert.ok(preview.includes("const shouldPlay = playing && !frozen && playbackRate >= 0;"));
});

test("E3: preview audio mounts active clips with fades, ducking and shuttle rate", () => {
  let project = model.createBlankProject("audio-preview");
  const audioTrack = project.tracks.find((track) => track.kind === "audio")!;
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "music", start: 0, duration: 4, fadeIn: 1, fadeOut: 1 }),
    kind: "audio",
    assetId: "asset-music",
    sourceSpan: 4,
    volume: 1,
    ducking: true,
  });
  const fading = model.audioMixAt(project, 0.5);
  assert.equal(fading.length, 1);
  assert.ok(Math.abs(fading[0].gain - 0.5) < 1e-6, "fade-in should halve the preview element gain");
  assert.ok(Math.abs(model.audioMixAt(project, 2)[0].gain - 1) < 1e-6);
  assert.ok(Math.abs(model.audioMixAt(project, 3.5)[0].gain - 0.5) < 1e-6, "fade-out should taper the preview gain");

  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "voice", start: 0, duration: 2 }),
    kind: "audio",
    assetId: "asset-voice",
    sourceSpan: 2,
    volume: 1,
  });
  const mixed = model.audioMixAt(project, 1);
  const byId = Object.fromEntries(mixed.map((item) => [item.clip.id, item.gain]));
  assert.ok(Math.abs(byId.music - 0.28) < 1e-6, "ducking bed should drop to 28% under voice");
  assert.ok(Math.abs(byId.voice - 1) < 1e-6);
  assert.ok(Math.abs(model.audioGainAt(project, 1) - 1.28) < 1e-6);
  assert.equal(model.audioMixAt(project, 1.75).length, 2, "both elements stay mounted until their clips end");
  const loud = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "loud", start: 5, duration: 2 }),
    kind: "audio",
    assetId: "asset-loud",
    sourceSpan: 2,
    volume: 2,
  });
  assert.ok(Math.abs(model.audioMixAt(loud, 6)[0].gain - 2) < 1e-6, "mix gain above unity must survive for WebAudio");

  const audioStart = preview.indexOf("function PreviewAudio");
  const audioEnd = preview.indexOf("export interface StudioPreviewProps");
  assert.ok(audioStart > 0 && audioEnd > audioStart, "PreviewAudio component missing");
  const audioPreview = preview.slice(audioStart, audioEnd);
  assert.ok(audioPreview.includes("<audio"));
  assert.ok(audioPreview.includes("data-studio-audio={clip.id}"));
  assert.ok(audioPreview.includes("const mediaRate = previewMediaRate(clip.speed, playbackRate);"));
  assert.ok(audioPreview.includes("const shouldPlay = playing && !frozen && playbackRate >= 0;"));
  assert.ok(audioPreview.includes("el.currentTime = target;"));
  // HTMLAudioElement.volume caps at 1, so gains above unity go through a WebAudio
  // GainNode while the element stays at unity; no-WebAudio browsers fall back.
  assert.ok(audioPreview.includes("createMediaElementSource"));
  assert.ok(audioPreview.includes("const node = ctx.createGain();"));
  assert.ok(audioPreview.includes("active.gain.value = Math.max(0, gain);"));
  assert.ok(audioPreview.includes("el.volume = 1;"));
  assert.ok(audioPreview.includes("el.volume = volume;"));
  assert.ok(audioPreview.includes("void graph.current?.ctx.resume().catch(() => {});"));
  assert.ok(audioPreview.includes("data-audio-gain={gain.toFixed(3)}"));
  assert.ok(preview.includes("previewAudioSources = new WeakMap<HTMLAudioElement, MediaElementAudioSourceNode>()"));
  assert.ok(preview.includes("audioMixAt(project, playhead, assets, assetPeaks)"));
  assert.ok(preview.includes("audioGainAt(project, playhead, assets, assetPeaks)"));
  assert.ok(audioPreview.includes("node.connect(previewMixInput(ctx))"));
  assert.ok(audioPreview.includes("}, [gain, mediaRate, reverse, shouldPlay, target, trim, url, volume]);"));
  assert.ok(preview.includes("createWaveShaper"));
  assert.ok(preview.includes("studioLimiterCurve()"));
  assert.ok(audioPreview.includes("const volume = Math.min(1, Math.max(0, gain * trim));"));
  assert.ok(audioPreview.includes("data-audio-trim={trim.toFixed(6)}"));
  assert.ok(preview.includes("let previewTrimValue = 1;"));
  assert.ok(preview.includes("limiter.connect(trim);"));
  assert.ok(preview.includes("trim.connect(ctx.destination);"));
  assert.ok(preview.includes("function setPreviewMixTrim("));
  assert.ok(preview.includes("core.studio_preview_trim({ project, capped })"));
  assert.ok(preview.includes("data-preview-trim={previewTrim.toFixed(6)}"));
  assert.ok(preview.includes('data-preview-capped={capped ? "1" : "0"}'));
  assert.ok(clipStudio.includes("capped={(EXPORT_PRESETS.find"));
  assert.ok(clipStudio.includes("onPresetChange={setExportPresetId}"));
});

test("E3: overlapping audio clips ramp the preview gain like the FFmpeg audio crossfade", () => {
  let project = model.createBlankProject("audio-crossfade-preview");
  project = { ...project, autoCrossfade: true };
  const audioTrack = project.tracks.find((track) => track.kind === "audio")!;
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "audio-a", start: 0, duration: 4 }),
    kind: "audio",
    assetId: "asset-a",
    sourceSpan: 4,
    volume: 1,
  });
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "audio-b", start: 2, duration: 4 }),
    kind: "audio",
    assetId: "asset-b",
    sourceSpan: 4,
    volume: 1,
  });
  const clips = project.tracks.find((track) => track.id === audioTrack.id)!.clips;
  assert.equal(clips[0].crossfade, 2, "audio overlap must compute the same 2s crossfade as video");
  assert.equal(clips[1].crossfade, 0);
  const gainAt = (time: number) =>
    Object.fromEntries(model.audioMixAt(project, time).map((item) => [item.clip.id, item.gain]));
  const start = gainAt(2.5);
  assert.ok(Math.abs(start["audio-a"] - 0.75) < 1e-6, "fading-out audio clip should be at 75%");
  assert.ok(Math.abs(start["audio-b"] - 0.25) < 1e-6, "fading-in audio clip should be at 25%");
  const middle = gainAt(3);
  assert.ok(Math.abs(middle["audio-a"] - 0.5) < 1e-6);
  assert.ok(Math.abs(middle["audio-b"] - 0.5) < 1e-6);
  const end = gainAt(3.5);
  assert.ok(Math.abs(end["audio-a"] - 0.25) < 1e-6);
  assert.ok(Math.abs(end["audio-b"] - 0.75) < 1e-6);
  assert.ok(Math.abs(gainAt(1.5)["audio-a"] - 1) < 1e-6, "no fade before the overlap begins");
  assert.ok(Math.abs(gainAt(4.5)["audio-b"] - 1) < 1e-6, "no fade after the overlap ends");
  const buildAudioStart = studioRs.indexOf("fn build_audio_node(");
  const buildAudioEnd = studioRs.indexOf("fn overlay_layer(", buildAudioStart);
  assert.ok(buildAudioStart >= 0 && buildAudioEnd > buildAudioStart);
  assert.ok(
    studioRs.slice(buildAudioStart, buildAudioEnd).includes("clip_fades(clip, siblings)"),
    "Rust build_audio_node must consume the same clip_fades() envelope as preview audioMixAt()",
  );
});

test("E3: preview ducking ignores muted and audio-less clips like the Rust mixer", () => {
  let project = model.createBlankProject("audio-duck-filter");
  project = { ...project, autoCrossfade: false };
  const audioTrack = project.tracks.find((track) => track.kind === "audio")!;
  const videoTrack = project.tracks.find((track) => track.kind === "video")!;
  const asset = (id: string, hasAudio: boolean, kind: StudioAsset["kind"] = "audio"): StudioAsset => ({
    id,
    name: id,
    kind,
    path: `mock://local/${id}`,
    durationSec: 4,
    width: kind === "video" ? 640 : 0,
    height: kind === "video" ? 360 : 0,
    fps: kind === "video" ? 30 : 0,
    hasAudio,
    sizeBytes: 0,
  });
  const assets: Record<string, StudioAsset> = {
    "asset-bed": asset("asset-bed", true),
    "asset-muted-voice": asset("asset-muted-voice", true),
    "asset-silent-video": asset("asset-silent-video", false, "video"),
    "asset-audible-voice": asset("asset-audible-voice", true),
  };
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "bed", start: 0, duration: 4 }),
    kind: "audio",
    assetId: "asset-bed",
    sourceSpan: 4,
    volume: 1,
    ducking: true,
  });
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "muted-voice", start: 0, duration: 2 }),
    kind: "audio",
    assetId: "asset-muted-voice",
    sourceSpan: 2,
    volume: 0,
  });
  project = model.addClip(project, videoTrack.id, {
    ...model.blankClip({ id: "silent-video", start: 0, duration: 2 }),
    kind: "media",
    assetId: "asset-silent-video",
    sourceSpan: 2,
    volume: 1,
  });
  const muted = model.audioMixAt(project, 1, assets);
  assert.deepEqual(muted.map((item) => item.clip.id), ["bed"], "muted/silent clips must not mount or count as voice");
  assert.ok(Math.abs(muted[0].gain - 1) < 1e-6, "muted voice must not duck the bed");
  assert.ok(Math.abs(model.audioGainAt(project, 1, assets) - 1) < 1e-6);

  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "audible-voice", start: 0, duration: 2 }),
    kind: "audio",
    assetId: "asset-audible-voice",
    sourceSpan: 2,
    volume: 1,
  });
  const audible = model.audioMixAt(project, 1, assets);
  const byId = Object.fromEntries(audible.map((item) => [item.clip.id, item.gain]));
  assert.equal(audible.length, 2, "audible voice and bed mount, silent media stays excluded");
  assert.ok(Math.abs(byId.bed - 0.28) < 1e-6, "audible voice still ducks the bed");
  assert.ok(Math.abs(byId["audible-voice"] - 1) < 1e-6);
  assert.ok(Math.abs(model.audioGainAt(project, 1, assets) - 1.28) < 1e-6);
});

test("E3: audio mix parity contract is shared by the preview and the Rust renderer", () => {
  // One deterministic contract: ducking 0.28, peak-driven normalize target
  // 0.88 (0.25..4x = +/-12 dB), and a shared 0.89 soft-knee limiter with
  // 0.88 knee. The ~1 dBFS headroom keeps decoded AAC peaks below 0 dBFS.
  // FFmpeg's content-dependent dynaudnorm/sidechaincompress/alimiter are gone.
  assert.equal(model.STUDIO_DUCKING_GAIN, 0.28);
  assert.equal(model.STUDIO_NORMALIZE_TARGET_PEAK, 0.88);
  assert.equal(model.STUDIO_NORMALIZE_MIN_GAIN, 0.25);
  assert.equal(model.STUDIO_NORMALIZE_MAX_GAIN, 4);
  assert.equal(model.STUDIO_MIX_CEILING, 0.89);
  assert.equal(model.STUDIO_LIMITER_KNEE, 0.88);
  assert.equal(model.STUDIO_LIMITER_OVERSAMPLE, "4x");
  assert.equal(model.STUDIO_LIMITER_OVERSAMPLE_RATE, 192000);
  assert.equal("STUDIO_NORMALIZE_GAIN" in model, false, "the old fixed 1.12x normalize must be gone");

  assert.equal(model.normalizeGainForPeak(0), 1);
  assert.equal(model.normalizeGainForPeak(0.0001), 1);
  assert.ok(Math.abs(model.normalizeGainForPeak(0.25) - 3.52) < 1e-9);
  assert.ok(Math.abs(model.normalizeGainForPeak(0.88) - 1) < 1e-9);
  assert.ok(Math.abs(model.normalizeGainForPeak(0.9) - (0.88 / 0.9)) < 1e-9);
  assert.ok(Math.abs(model.normalizeGainForPeak(1) - 0.88) < 1e-9);
  assert.equal(model.normalizeGainForPeak(0.01), 4);
  assert.equal(model.normalizeGainForPeak(10), 0.25);
  assert.equal(model.peakFromBuckets([0.2, 0.75, Number.NaN]), 0.75);
  assert.ok(
    Math.abs(
      model.peakAcrossChannels([
        new Float32Array([0.35, -0.35, 0.1]),
        new Float32Array([-0.35, 0.35, 0.1]),
      ]) - 0.35,
    ) < 1e-6,
    "anti-phase stereo must keep the per-channel peak instead of cancelling",
  );
  assert.ok(
    Math.abs(
      model.peakAcrossChannels([new Float32Array([0, 0]), new Float32Array([0.6, -0.6])]) - 0.6,
    ) < 1e-6,
  );

  assert.equal(model.studioLimiterSample(0.5), 0.5);
  assert.equal(model.studioLimiterSample(-0.88), -0.88);
  assert.ok(Math.abs(model.studioLimiterSample(0.96) - (0.88 + 0.01 * ((2 * (0.96 - 0.88) / 0.12) - ((0.96 - 0.88) / 0.12) ** 2))) < 1e-9);
  assert.equal(model.studioLimiterSample(1), 0.89);
  assert.equal(model.studioLimiterSample(-1), -0.89);
  assert.equal(model.studioLimiterSample(2), 0.89);
  assert.equal(model.studioLimiterSample(-2), -0.89);
  const curve = model.studioLimiterCurve();
  assert.equal(curve.length, model.STUDIO_LIMITER_SAMPLES);
  assert.ok(Math.abs(curve[0] + 0.89) < 1e-6);
  assert.ok(Math.abs(curve[curve.length - 1] - 0.89) < 1e-6);
  assert.equal(curve[(curve.length - 1) / 2], 0);

  assert.ok(studioRs.includes("const AUDIO_DUCKING_GAIN: f64 = 0.28;"), "Rust ducking gain must stay 0.28");
  assert.ok(studioRs.includes("const AUDIO_NORMALIZE_TARGET_PEAK: f64 = 0.88;"));
  assert.ok(studioRs.includes("const AUDIO_NORMALIZE_MIN_GAIN: f64 = 0.25;"));
  assert.ok(studioRs.includes("const AUDIO_NORMALIZE_MAX_GAIN: f64 = 4.0;"));
  assert.ok(studioRs.includes("const AUDIO_MIX_CEILING: f64 = 0.89;"));
  assert.ok(studioRs.includes("const AUDIO_LIMITER_KNEE: f64 = 0.88;"));
  assert.ok(studioRs.includes("const AUDIO_LIMITER_OVERSAMPLE_RATE: u32 = 192_000;"));
  assert.ok(studioRs.includes("const AUDIO_AAC_TRUE_PEAK_TARGET_DB: f64 = -0.25;"));
  assert.ok(studioRs.includes("const AUDIO_AAC_TRIM_SAFETY: f64 = 0.96;"));
  assert.ok(studioRs.includes("const AUDIO_AAC_TRIM_MIN: f64 = 0.25;"));
  assert.ok(studioRs.includes("const AUDIO_AAC_TRIM_ATTEMPTS: usize = 4;"));
  assert.ok(studioRs.includes("const AUDIO_AAC_TRIM_MAX_PROBES: usize = 6;"));
  assert.ok(studioRs.includes("fn next_aac_trim("));
  assert.ok(studioRs.includes("for attempt in 0..AUDIO_AAC_TRIM_MAX_PROBES {"));
  assert.ok(studioRs.includes("fn parse_ebur128_true_peak_db("));
  assert.ok(studioRs.includes("async fn compute_aac_audio_trim("));
  assert.ok(studioRs.includes("let (audio_trim, _) = compute_aac_audio_trim("));
  assert.ok(studioRs.includes("const AUDIO_PREVIEW_TRIM_MAX_DURATION: f64 = 360.0;"));
  assert.ok(studioRs.includes("const AUDIO_PREVIEW_TRIM_TIMEOUT: Duration = Duration::from_secs(20);"));
  assert.ok(studioRs.includes("fn bounded_preview_trim("));
  assert.ok(studioRs.includes("fn preview_probe_timeout("));
  assert.ok(studioRs.includes("Some(deadline),"));
  assert.ok(studioRs.includes("long-noise-190s.wav"));
  assert.ok(studioRs.includes("async fn resolve_project_media("));
  assert.ok(studioRs.includes("async fn preview_trim_core("));
  assert.ok(studioRs.includes("pub async fn studio_preview_trim("));
  assert.ok(studioRs.includes("resolve_project_media(root, &project, &settings).await?;"));
  assert.ok(
    studioRs.includes("tokio::time::timeout(\n        AUDIO_PREVIEW_TRIM_TIMEOUT + Duration::from_secs(2),"),
    "preview probe must be wall-clock bounded",
  );
  assert.ok(mock.includes("async studio_preview_trim("));
  assert.ok(tauri.includes('"studio_preview_trim"'));
  assert.ok(bindings.includes("studio_preview_trim(req: StudioPreviewTrimRequest)"));
  assert.ok(studioRs.includes('"ebur128=peak=true".into()'));
  assert.ok(studioRs.includes("fn build_render_plan_with_audio("));
  assert.ok(mock.includes("audioTrim: 1,"));
  assert.ok(studioRs.includes("fn normalize_gain_for_peak("));
  assert.ok(studioRs.includes("gain *= normalize_gain_for_peak(asset.peak);"));
  assert.ok(studioRs.includes("fn audio_limiter_expr("));
  assert.ok(
    studioRs.includes(
      "aresample={AUDIO_LIMITER_OVERSAMPLE_RATE},aeval=exprs='{}':c=stereo,aresample=48000",
    ),
    "Rust limiter must run the shared curve at 4x before downsampling",
  );
  assert.ok(
    preview.includes("limiter.oversample = STUDIO_LIMITER_OVERSAMPLE;"),
    "preview WaveShaper must use the shared 4x oversample setting",
  );
  assert.ok(
    studioRs.includes('"-aac_pns".into(),') && studioRs.includes('"-aac_tns".into(),'),
    "delivery AAC must disable PNS/TNS overshoot on dense noise and high-frequency tones",
  );
  assert.ok(studioRs.includes("astats=metadata=0:reset=0"));
  assert.ok(!studioRs.includes("aformat=channel_layouts=mono,astats"), "normalize must not mono-downmix stereo");
  assert.ok(
    mock.includes("stereoDownmixPeak(channels)"),
    "browser peak must use the FFmpeg-matching stereo downmix peak",
  );
  assert.ok(studioRs.includes("fn has_ffmpeg_stereo_downmix("));
  assert.ok(studioRs.includes("fn audio_peak_filter("));
  assert.ok(studioRs.includes("matches!(channels, 4 | 6 | 8)"));
  assert.ok(studioRs.includes("analyze_audio_peak(&ffmpeg, &source, probe.channels)"));
  assert.ok(studioRs.includes("aformat=sample_fmts=fltp:channel_layouts=stereo,astats=metadata=0:reset=0"));
  assert.ok(studioRs.includes("pub channels: u32,"));
  assert.ok(studioRs.includes("let mut channels = 0u32;"));
  assert.ok(studioRs.includes("channels: probe.channels,"));
  assert.ok(studioRs.includes("pub channels: u32,"));
  assert.ok(studioRs.includes(".v2.peaks"), "peaks cache must invalidate pre-downmix raw peaks");
  assert.ok(preview.includes("stereoDownmixTaps(channels)"));
  assert.ok(preview.includes("ctx.createChannelSplitter(channels)"));
  assert.ok(preview.includes("ctx.createChannelMerger(2)"));
  assert.ok(preview.includes("}, [channels]);"), "legacy assets must rebuild the graph when channels arrive");
  assert.ok(preview.includes('channels={asset?.channels || assetChannels[clip.assetId ?? ""] || 0}'));
  assert.ok(preview.includes("setAssetChannels"), "studio_peaks channels backfill is wired");
  assert.ok(mock.includes("channels: decoded.numberOfChannels"));
  const studioProd = studioRs.slice(0, studioRs.indexOf("#[cfg(test)]"));
  assert.ok(studioProd.length > 1000, "studio.rs production section missing");
  for (const banned of ["sidechaincompress=", "dynaudnorm=", "alimiter="]) {
    assert.ok(!studioProd.includes(banned), `content-dependent ${banned} must be gone`);
  }
  assert.ok(studioRs.includes("aeval=exprs='{}':c=stereo,aformat=sample_fmts=fltp:channel_layouts=stereo[{}]"));
  assert.ok(studioRs.includes("audio_duck_exprs(&windows)"));
  assert.ok(studioRs.includes("let mut gain = clip.volume;"));
  assert.ok(studioRs.includes("fn merge_audio_windows("));
  assert.ok(studioRs.includes("fn intersect_audio_windows("));
  assert.ok(studioRs.includes("fn audio_duck_sample("));
  assert.ok(studioRs.includes("fn audio_duck_exprs("));

  let project = model.createBlankProject("audio-contract-parity");
  project = { ...project, autoCrossfade: false };
  const audioTrack = project.tracks.find((track) => track.kind === "audio")!;
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "bed", start: 0, duration: 4 }),
    kind: "audio",
    assetId: "asset-bed",
    sourceSpan: 4,
    volume: 0.5,
    ducking: true,
    normalize: true,
  });
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "voice", start: 2, duration: 2 }),
    kind: "audio",
    assetId: "asset-voice",
    sourceSpan: 2,
    volume: 1,
    normalize: true,
  });
  const peaks = { "asset-bed": 0.25, "asset-voice": 0.5 };
  const ducked = Object.fromEntries(
    model.audioMixAt(project, 2.5, {}, peaks).map((item) => [item.clip.id, item.gain]),
  );
  assert.ok(Math.abs(ducked.bed - 0.5 * 0.28 * 3.52) < 1e-9, "bed gain should be volume*ducking*peak-normalize");
  assert.ok(Math.abs(ducked.voice - 1.76) < 1e-9, "voice gain should be volume*peak-normalize");
  const beforeVoice = model.audioMixAt(project, 1, {}, peaks);
  assert.equal(beforeVoice.length, 1, "voice is inactive before 2s");
  assert.ok(Math.abs(beforeVoice[0].gain - 0.5 * 3.52) < 1e-9, "no ducking without an active voice");
  // A quiet-but-audible voice (volume 0.001) still ducks, matching the Rust
  // timeline windows; only clips at/below the 0.0001 floor stop counting.
  const quiet = model.updateClip(project, "voice", { volume: 0.001 });
  const quietMix = Object.fromEntries(
    model.audioMixAt(quiet, 2.5, {}, peaks).map((item) => [item.clip.id, item.gain]),
  );
  assert.ok(Math.abs(quietMix.bed - 0.5 * 0.28 * 3.52) < 1e-9, "quiet voice must duck the same as a loud one");
  const silent = model.updateClip(project, "voice", { volume: 0.0001 });
  const silentMix = Object.fromEntries(
    model.audioMixAt(silent, 2.5, {}, peaks).map((item) => [item.clip.id, item.gain]),
  );
  assert.ok(Math.abs(silentMix.bed - 0.5 * 3.52) < 1e-9, "clips at/below 0.0001 are dropped like Rust build_audio_node");
});

test("E3: ducking boundaries match the preview sample grid instead of FFmpeg's frame gate", () => {
  // Preview ducking is an exact timeline predicate: a ducking clip drops to
  // 0.28 at the first instant where an audible non-ducking voice overlaps,
  // and returns to unity at the exact instant the voice ends. The export
  // used `volume=0.28:enable='gte(t,...)*lt(t,...)'`, which FFmpeg evaluates
  // once per audio filter frame (1024-4096 samples), so its 0.28 step arrived
  // up to a whole frame late. Rust now emits a sample-indexed `aeval` gate;
  // this test pins the preview half of that contract at 48 kHz neighbors.
  let project = model.createBlankProject("duck-boundary");
  project = { ...project, autoCrossfade: false };
  const audioTrack = project.tracks.find((track) => track.kind === "audio")!;
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "bed", start: 0, duration: 4 }),
    kind: "audio",
    assetId: "asset-bed",
    sourceSpan: 4,
    volume: 1,
    ducking: true,
  });
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "voice", start: 1, duration: 1 }),
    kind: "audio",
    assetId: "asset-voice",
    sourceSpan: 1,
    volume: 1,
  });
  const bedGainAt = (time: number): number =>
    model.audioMixAt(project, time).find((item) => item.clip.id === "bed")?.gain ?? Number.NaN;
  const sample = 1 / 48000;
  assert.ok(Math.abs(bedGainAt(1 - sample) - 1) < 1e-9, "bed must be unducked on the sample before the voice starts");
  assert.ok(Math.abs(bedGainAt(1) - 0.28) < 1e-9, "bed must duck on the voice's first 48 kHz sample");
  assert.ok(Math.abs(bedGainAt(1 + sample) - 0.28) < 1e-9);
  assert.ok(Math.abs(bedGainAt(2 - sample) - 0.28) < 1e-9, "bed must stay ducked through the voice's last sample");
  assert.ok(Math.abs(bedGainAt(2) - 1) < 1e-9, "bed must be unducked on the voice's first sample after its end");
  assert.ok(Math.abs(bedGainAt(2 + sample) - 1) < 1e-9);

  // Rust must derive the same 48 kHz sample indices (inclusive start,
  // exclusive end) and feed them to `aeval`'s global sample counter, not to
  // FFmpeg's per-frame `volume` enable timeline gate.
  assert.ok(studioRs.includes("let first = audio_duck_sample(*start);"));
  assert.ok(studioRs.includes("let after_last = audio_duck_sample(*end);"));
  assert.ok(studioRs.includes("format!(\"gte(n,{first})*lt(n,{after_last})\")"));
  assert.ok(studioRs.includes("(seconds.max(0.0) * 48_000.0 - 1e-6).ceil() as u64"));
  assert.ok(!studioRs.includes("volume={AUDIO_DUCKING_GAIN:.4}:enable='"));
  assert.ok(!studioRs.includes(`fn audio_duck_enable(`));
});

test("E3: preview AAC trim probe is keyed by the audio mix and delivery tier", () => {
  let project = model.createBlankProject("preview-trim-signature");
  const audioTrack = project.tracks.find((track) => track.kind === "audio")!;
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "clip-a", start: 0, duration: 4 }),
    kind: "audio",
    assetId: "asset-a",
    sourceSpan: 4,
    volume: 1,
    normalize: true,
  });
  const base = model.previewAudioSignature(project, false);
  assert.notEqual(base, model.previewAudioSignature(project, true), "capped 128k tier must change the probe key");
  assert.equal(
    base,
    model.previewAudioSignature({ ...project, name: "renamed", updatedAt: "2000-01-01T00:00:00.000Z" }, false),
    "project name/metadata must not re-trigger the AAC probe",
  );
  assert.notEqual(
    base,
    model.previewAudioSignature(model.updateClip(project, "clip-a", { volume: 0.8 }), false),
    "volume edits must invalidate the cached trim",
  );
  assert.notEqual(
    base,
    model.previewAudioSignature(model.updateClip(project, "clip-a", { normalize: false }), false),
    "normalize edits must invalidate the cached trim",
  );
  const assets: Record<string, StudioAsset> = {
    "asset-a": {
      id: "asset-a",
      name: "a.wav",
      kind: "audio",
      path: "mock://a.wav",
      durationSec: 4,
      width: 0,
      height: 0,
      fps: 0,
      hasAudio: true,
      sizeBytes: 0,
    },
  };
  assert.equal(model.projectHasAudio(project, assets), true);
  assert.equal(model.projectHasAudio(model.updateClip(project, "clip-a", { volume: 0 }), assets), false);
  const muted = {
    ...project,
    tracks: project.tracks.map((track) => (track.id === audioTrack.id ? { ...track, muted: true } : track)),
  };
  assert.equal(model.projectHasAudio(muted, assets), false, "muted audio tracks must not trigger a probe");
});

test("E3: normalized/ducked AAC trim cache invalidates on fade-envelope edits", () => {
  let project = model.createBlankProject("trim-envelope-signature");
  project.autoCrossfade = false;
  const audioTrack = project.tracks.find((track) => track.kind === "audio")!;
  // A normalized ducking bed under a normalized voice clip. Rust
  // `clip_fades()` / preview `transitionAlpha()` feed all four envelope fields
  // below into the same graph that `preview_trim_core` probes through FFmpeg.
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "bed", start: 0, duration: 4 }),
    kind: "audio",
    assetId: "asset-a",
    sourceSpan: 4,
    volume: 1,
    normalize: true,
    ducking: true,
  });
  project = model.addClip(project, audioTrack.id, {
    ...model.blankClip({ id: "voice", start: 2, duration: 4 }),
    kind: "audio",
    assetId: "asset-b",
    sourceSpan: 4,
    volume: 1,
    normalize: true,
    ducking: false,
  });
  const base = model.previewAudioSignature(project, false);
  const fade = model.updateClip(
    model.updateClip(project, "bed", { transition: "fade", transitionDuration: 2 }),
    "voice",
    { transition: "fade", transitionDuration: 2 },
  );
  const fadeShort = model.updateClip(
    model.updateClip(project, "bed", { transition: "fade", transitionDuration: 0.75 }),
    "voice",
    { transition: "fade", transitionDuration: 0.75 },
  );
  assert.notEqual(
    model.previewAudioSignature(fade, false),
    base,
    "one-click transition must invalidate the normalized/ducking AAC trim probe",
  );
  assert.notEqual(
    model.previewAudioSignature(fadeShort, false),
    model.previewAudioSignature(fade, false),
    "transitionDuration must invalidate the normalized/ducking AAC trim probe",
  );
  const autoCrossfade = model.normalizeProject({
    ...model.cloneProject(project),
    autoCrossfade: true,
  });
  assert.ok(
    autoCrossfade.tracks.find((track) => track.id === audioTrack.id)!.clips.some((clip) => clip.crossfade > 0),
    "the regression fixture must derive a real overlap crossfade",
  );
  assert.notEqual(
    model.previewAudioSignature(autoCrossfade, false),
    base,
    "auto-crossfade/crossfade must invalidate the normalized/ducking AAC trim probe",
  );
});

test("E3: paused frame stepping seeks the preview video immediately", () => {
  const project = model.createBlankProject("frame-step");
  const step = 1 / project.fps;
  assert.ok(step > 0.002 && step < 0.18, "frame step must need the scrubbing tolerance path");
  const decision = previewSync.previewVideoSyncDecision({
    target: step,
    audioTime: null,
    audioSeeking: false,
    currentTime: 0,
    seeking: false,
    mediaRate: 1,
    shouldPlay: false,
    reverse: false,
    timelineJump: false,
    msSinceLastSeek: 1000,
  });
  assert.equal(decision.seek, true, "a 1/60 s paused step must seek immediately");
  assert.equal(decision.playbackRate, 1);
  assert.equal(previewSync.PREVIEW_PAUSED_SYNC_TOLERANCE, 0.002);
  assert.ok(preview.includes("previewVideoSyncDecision({"));
  assert.ok(preview.includes("if (video.current) syncVideo(video.current);"));
  assert.ok(preview.includes("if (bgVideo.current) syncVideo(bgVideo.current);"));
});

/* ───────────────────────── E3: universal effects ───────────────────────── */

test("E3: keyframes ease linearly vs ease-in-out and hold endpoints", () => {
  assert.equal(model.easingValue(0.5, "linear"), 0.5);
  assert.equal(model.easingValue(0.5, "ease-in-out"), 0.5);
  assert.ok(model.easingValue(0.25, "ease-in-out") < 0.25);
  assert.ok(model.easingValue(0.75, "ease-in-out") > 0.75);
  assert.equal(model.easingValue(-2, "ease-in-out"), 0);
  assert.equal(model.easingValue(5, "linear"), 1);

  const clip = model.blankClip({
    id: "kf",
    start: 0,
    duration: 4,
    keyframes: [
      model.makeKeyframe(0, { posX: 0, posY: 0, scale: 1, rotation: 0, opacity: 1 }),
      model.makeKeyframe(2, { posX: 0.5, posY: 0.25, scale: 1.5, rotation: 10, opacity: 0.5 }),
    ],
  });
  clip.keyframes[1].at = 2;
  const start = model.transformAt(clip, 0);
  const mid = model.transformAt(clip, 1);
  const end = model.transformAt(clip, 2);
  assert.equal(mid.posX, 0.25);
  assert.equal(mid.scale, 1.25);
  assert.equal(mid.rotation, 5);
  assert.equal(mid.opacity, 0.75);
  assert.deepEqual({ x: start.posX, s: start.scale }, { x: 0, s: 1 });
  assert.deepEqual({ x: end.posX, s: end.scale }, { x: 0.5, s: 1.5 });
});

test("E3: one-click effects cover speed/freeze/PiP/chroma/blend/blur/color/audio", () => {
  let project = model.createBlankProject("effects");
  const trackId = project.tracks[0].id;
  const audioTrackId = project.tracks[1].id;
  project = model.addClip(project, trackId, model.blankClip({ id: "v", start: 0, duration: 5, sourceSpan: 5 }));
  project = model.addClip(project, audioTrackId, {
    ...model.blankClip({ id: "music", start: 0, duration: 5 }),
    kind: "audio",
    assetId: "asset-music",
    ducking: true,
  });
  project = model.addClip(project, audioTrackId, {
    ...model.blankClip({ id: "voice", start: 1, duration: 2 }),
    kind: "audio",
    assetId: "asset-voice",
    ducking: false,
  });

  project = model.applyOneClickEffect(project, "v", { type: "speed", speed: 2 });
  assert.equal(model.locateClip(project, "v")!.clip.speed, 2);
  project = model.applyOneClickEffect(project, "v", { type: "speed", speed: 16 });
  assert.equal(model.locateClip(project, "v")!.clip.speed, model.MAX_SPEED, "speed clamps to 4x");
  project = model.applyOneClickEffect(project, "v", { type: "speed", speed: 0.01 });
  assert.equal(model.locateClip(project, "v")!.clip.speed, model.MIN_SPEED, "speed clamps to 0.25x");
  project = model.applyOneClickEffect(project, "v", { type: "speed", speed: 1 });
  project = model.applyOneClickEffect(project, "v", { type: "freeze", seconds: 1.5 });
  assert.equal(model.locateClip(project, "v")!.clip.freeze, 1.5);
  project = model.applyOneClickEffect(project, "v", { type: "pip" });
  const pip = model.locateClip(project, "v")!.clip;
  assert.ok(pip.scale < 1 && pip.posX > 0 && pip.posY < 0, "PiP must shrink and corner the clip");
  project = model.applyOneClickEffect(project, "v", { type: "chroma", enabled: true });
  assert.equal(model.locateClip(project, "v")!.clip.chromaKey.enabled, true);
  project = model.applyOneClickEffect(project, "v", { type: "blend", blend: "screen" });
  assert.equal(model.locateClip(project, "v")!.clip.blend, "screen");
  project = model.applyOneClickEffect(project, "v", { type: "shorts-blur", enabled: true });
  assert.equal(model.locateClip(project, "v")!.clip.backgroundBlur, true);
  project = model.applyOneClickEffect(project, "v", { type: "color", preset: "cinematic" });
  assert.equal(model.locateClip(project, "v")!.clip.colorPreset, "cinematic");
  project = model.applyOneClickEffect(project, "music", { type: "normalize", enabled: true });
  assert.equal(model.locateClip(project, "music")!.clip.normalize, true);
  project = model.applyOneClickEffect(project, "music", { type: "ducking", enabled: true });
  assert.equal(model.locateClip(project, "music")!.clip.ducking, true);

  // ducking: isolate music (ducking) + voice (not ducking) so the gain math is exact.
  let mix = model.createBlankProject("duck");
  mix = { ...mix, autoCrossfade: false };
  const musicTrack = mix.tracks[1].id;
  mix = model.addClip(mix, musicTrack, {
    ...model.blankClip({ id: "bed", start: 0, duration: 5 }),
    kind: "audio",
    assetId: "asset-bed",
    volume: 1,
    ducking: true,
  });
  mix = model.addClip(mix, musicTrack, {
    ...model.blankClip({ id: "vo", start: 1, duration: 2 }),
    kind: "audio",
    assetId: "asset-vo",
    volume: 1,
    ducking: false,
  });
  const withVoice = model.audioGainAt(mix, 1.5);
  const noVoice = model.audioGainAt(mix, 4.0);
  const unducked = model.audioGainAt(model.updateClip(mix, "bed", { ducking: false }), 1.5);
  assert.ok(withVoice < unducked, `ducked mix (${withVoice}) must sit below unducked (${unducked})`);
  assert.ok(Math.abs(withVoice - 1.28) < 1e-6, `bed should duck to 0.28 under voice, got ${withVoice}`);
  assert.ok(Math.abs(unducked - 2) < 1e-6, `unducked bed + voice should be 2, got ${unducked}`);
  assert.ok(Math.abs(noVoice - 1) < 1e-6, `un-ducked bed alone should be unity, got ${noVoice}`);
});

test("E3: mute/solo filtering and playhead-local decode window", () => {
  const project = model.createStressProject(60, 4);
  const soloTrack = project.tracks[0];
  const soloed = model.updateTrack(project, soloTrack.id, { solo: true });
  const active = model.visualClipsAt(soloed, 0.5);
  assert.ok(active.length > 0);
  assert.ok(active.every((entry) => entry.track.id === soloTrack.id), "solo must isolate a track");
  const muted = model.updateTrack(soloed, soloTrack.id, { muted: true });
  assert.equal(model.visualClipsAt(muted, 0.5).length, 0, "a muted solo track must not render");
  assert.equal(model.audioClipsAt(muted, 0.5).length, 0, "solo isolates audio tracks too");
  // 60 tracks x 4 clips = 240 clips, but only the clips touching the playhead decode.
  const decode = cache.decodeWindow(project.tracks, 0.5);
  assert.ok(decode.length >= 1 && decode.length <= project.tracks.length);
});

test("E3: caption and sticker clips render their actual graphics in preview", () => {
  let project = model.addTrack(model.createBlankProject("graphics"), "text");
  const textTrack = project.tracks.find((track) => track.kind === "text")!;
  project = model.addClip(project, textTrack.id, model.makeTextClip(0));
  project = model.addTrack(project, "sticker");
  const stickerTrack = project.tracks.find((track) => track.kind === "sticker")!;
  project = model.addClip(project, stickerTrack.id, model.makeStickerClip(0, "★", "#F5D06E"));
  const active = model.visiblePreviewClipsAt(project, 0.5, {}, {});
  assert.deepEqual(new Set(active.map((item) => item.clip.kind)), new Set(["text", "sticker"]));
  assert.ok(preview.includes('className="studio-graphic studio-caption"'));
  assert.ok(preview.includes('data-graphic="text"'));
  assert.ok(preview.includes("{captionText}"));
  assert.ok(preview.includes('"--graphic-scale": `${clip.text.fontSize / 1920}`'));
  assert.ok(preview.includes("color: clip.text.color"));
  assert.ok(preview.includes("background: clip.text.background"));
  assert.ok(preview.includes("fontWeight: clip.text.bold ? 700 : 400"));
  assert.ok(preview.includes("textAlign: clip.text.align"));
  assert.ok(preview.includes('className="studio-graphic studio-sticker"'));
  assert.ok(preview.includes('data-graphic="sticker"'));
  assert.ok(preview.includes("{clip.sticker.glyph}"));
  assert.ok(preview.includes('"--graphic-scale": `${clip.sticker.size / 1920}`'));
  assert.ok(preview.includes("color: clip.sticker.color"));
  assert.ok(preview.includes("background: clip.sticker.background"));
  assert.ok(studioCss.includes("container-type: inline-size"));
  assert.ok(studioCss.includes("--graphic-size: calc(100cqw * var(--graphic-scale))"));
  assert.ok(studioCss.includes("font-size: var(--graphic-size)"));
  assert.ok(studioCss.includes("white-space: pre;"));
  assert.ok(studioCss.includes(".studio-caption {"));
  assert.ok(studioCss.includes(".studio-sticker {"));
});

test("E3: overlapping captions use the same 2s auto-crossfade cap as FFmpeg", () => {
  let project = model.createBlankProject("crossfade-cap");
  project = model.addTrack(project, "text");
  const textTrack = project.tracks.find((track) => track.kind === "text")!;
  project = model.addClip(project, textTrack.id, {
    ...model.makeTextClip(0, "A"),
    id: "caption-a",
    duration: 4,
  });
  project = model.addClip(project, textTrack.id, {
    ...model.makeTextClip(1, "B"),
    id: "caption-b",
    duration: 4,
  });
  const clips = project.tracks.find((track) => track.id === textTrack.id)!.clips;
  assert.equal(clips[0].crossfade, 2, "the 3s overlap must still cap the preview crossfade at 2s");
  assert.equal(clips[1].crossfade, 0);
  const a = clips.find((clip) => clip.id === "caption-a")!;
  const b = clips.find((clip) => clip.id === "caption-b")!;
  assert.equal(model.transitionAlpha(a, clips, 2.0), 1);
  assert.equal(model.transitionAlpha(b, clips, 1.0), 0.5);
  assert.ok(Math.abs(model.transitionAlpha(a, clips, 2.5) - 0.75) < 1e-9);
  assert.ok(Math.abs(model.transitionAlpha(b, clips, 1.5) - 0.75) < 1e-9);
  assert.equal(model.transitionAlpha(a, clips, 3.0), 0.5);
  assert.equal(model.transitionAlpha(b, clips, 2.0), 1);

  const modelSource = source("src/studio/model.ts");
  assert.ok(modelSource.includes("MAX_AUTO_CROSSFADE = 2"), "preview must expose the shared cap");
  assert.ok(studioRs.includes("const MAX_AUTO_CROSSFADE: f64 = 2.0;"));
  const normalizeStart = studioRs.indexOf("fn normalize_project(");
  const normalizeEnd = studioRs.indexOf("fn project_summary(", normalizeStart);
  assert.ok(normalizeStart >= 0 && normalizeEnd > normalizeStart);
  const normalizeBlock = studioRs.slice(normalizeStart, normalizeEnd);
  assert.ok(normalizeBlock.includes(".min(MAX_AUTO_CROSSFADE)"));
});

test("E3: caption and sticker color presets apply in preview and FFmpeg text layers", () => {
  // Preview: the shared `.studio-preview-layer` style applies the CSS preset
  // filter to every visual kind, captions and stickers included.
  const transformStart = preview.indexOf("const transform = {");
  const transformEnd = preview.indexOf("const hue = hexToHue", transformStart);
  assert.ok(transformStart >= 0 && transformEnd > transformStart);
  const transformBlock = preview.slice(transformStart, transformEnd);
  assert.ok(transformBlock.includes("filter: previewFilter(clip) || undefined"));
  assert.ok(preview.includes('className={`studio-preview-layer ${clip.kind === "media" || clip.kind === "image" ? "is-media" : "is-graphic"}'));
  assert.ok(preview.includes("COLOR_PRESETS.find((p) => p.id === clip.colorPreset)"));

  // Preview is the color reference: CSS `filter` applies each preset's
  // functions in order to straight RGB of the flattened text+background element.
  const previewFilters = model.COLOR_PRESETS.map((preset) => preset.filter);
  for (const filter of [
    "sepia(.18) saturate(1.16) contrast(1.04)",
    "saturate(.92) hue-rotate(8deg) contrast(1.06)",
    "saturate(1.45) contrast(1.12)",
    "grayscale(1) contrast(1.12)",
    "contrast(1.16) saturate(.84) sepia(.10)",
  ]) {
    assert.ok(previewFilters.includes(filter), `preview COLOR_PRESETS missing ${filter}`);
  }

  // Export: text/sticker layers must not reuse the YUV media chain. FFmpeg's
  // hue/eq/colorbalance auto-scale RGBA to yuva444p and corrupt alpha/luma.
  // The graphic path draws opaque coverage masks, merges them with straight
  // CSS colors, then grades in 16-bit planar RGB before transforms.
  const textStart = studioRs.indexOf("fn build_text_layer(");
  const textEnd = studioRs.indexOf("fn finalize(", textStart);
  assert.ok(textStart >= 0 && textEnd > textStart);
  const textLayer = studioRs.slice(textStart, textEnd);
  assert.ok(textLayer.includes("graphic_color_grade_filters(clip.color_preset)"));
  assert.ok(!textLayer.includes("color_grade_chain(clip.color_preset)"), "graphic layer must not use the media YUV grade");
  assert.ok(textLayer.includes("format=gbrap16"));
  assert.ok(textLayer.includes("format=gbrap"));
  assert.ok(textLayer.includes("alphaextract,format=gray"));
  assert.ok(textLayer.includes("alphamerge"));
  assert.ok(textLayer.includes("box=1:boxcolor=white"));
  assert.ok(textLayer.includes("fontcolor=white:box=0"));
  assert.ok(textLayer.includes("overlay=format=gbrp"));
  assert.ok(textLayer.includes("colorchannelmixer=aa="));
  assert.ok(!textLayer.includes("alpha='"), "drawtext alpha premultiplies glyph/box colour");
  assert.ok(textLayer.includes("premultiply=inplace=1"));
  assert.ok(textLayer.includes("unpremultiply=inplace=1"));
  const gradeAt = textLayer.indexOf("graphic_color_grade_filters(clip.color_preset)");
  assert.ok(gradeAt < textLayer.indexOf("premultiply=inplace=1"), "grade must precede geometry premultiply");
  assert.ok(textLayer.indexOf("rotate=angle=") < textLayer.indexOf("unpremultiply=inplace=1"), "rotation must run premultiplied");
  const setsarAt = textLayer.indexOf('push("setsar=1"');
  assert.ok(textLayer.indexOf("unpremultiply=inplace=1") < setsarAt, "unpremultiply must precede setsar");

  const gradeStart = studioRs.indexOf("fn graphic_color_grade_filters(");
  const gradeEnd = studioRs.indexOf("/* Keep caption line breaks", gradeStart);
  assert.ok(gradeStart >= 0 && gradeEnd > gradeStart);
  const gradeFn = studioRs.slice(gradeStart, gradeEnd);
  assert.ok(gradeFn.includes("rgb_mixer_filter"));
  assert.ok(gradeFn.includes("rgb16_contrast_filter"));
  assert.ok(!gradeFn.includes("hue=") && !gradeFn.includes("eq=") && !gradeFn.includes("colorbalance="));
  assert.ok(studioRs.includes("fn css_grayscale()"));
  assert.ok(studioRs.includes("fn css_hue_rotate(degrees: f64)"));
  for (const preset of ["Warm", "Cool", "Vivid", "Mono", "Cinematic"]) {
    assert.ok(studioRs.includes(`StudioColorPreset::${preset} =>`), `missing ${preset} grade mapping`);
  }
});

test("E3: long Korean and English captions wrap identically in preview and FFmpeg", () => {
  const koreanExpected = ["가".repeat(35), "가".repeat(35), "가".repeat(10)].join("\n");
  assert.equal(model.wrapCaptionText("가".repeat(80), 42), koreanExpected);
  const mixedInput = "Fullmoon Clip Studio 긴 한글 자막 자동 줄바꿈과 overlay multiply 블렌드 정합";
  assert.equal(
    model.wrapCaptionText(mixedInput, 48),
    "Fullmoon Clip Studio 긴 한글 자막 자동 줄바꿈과 overlay\nmultiply 블렌드 정합",
  );
  assert.equal(model.wrapCaptionText("A\r\nB", 42), "A\nB", "manual line breaks are preserved");
  assert.equal(model.wrapCaptionText("", 42), "", "empty captions stay empty");

  // The preview must render the shared pre-wrapped text, and its layer must
  // constrain the inline graphic to the same 82% stage width as drawtext.
  assert.ok(preview.includes("wrapCaptionText(clip.text.content, clip.text.fontSize)"));
  assert.ok(studioCss.includes(".studio-preview-layer.is-graphic { width: 82%; max-width: 92%;"));
  assert.ok(studioCss.includes("white-space: pre;"));
  assert.ok(studioCss.includes("overflow-wrap: normal;"));
  const textStart = studioRs.indexOf("fn build_text_layer(");
  const textEnd = studioRs.indexOf("fn finalize(", textStart);
  assert.ok(textStart >= 0 && textEnd > textStart);
  const textLayer = studioRs.slice(textStart, textEnd);
  assert.ok(studioRs.includes("fn wrap_caption_text(content: &str, font_size: f64) -> String"));
  assert.ok(studioRs.includes("fn font_line_metrics(path: &Path) -> Option<f64>"));
  assert.ok(studioRs.includes("const PREVIEW_LINE_HEIGHT: f64 = 1.16"));
  assert.ok(textLayer.includes("wrap_caption_text(&content, font_size)"));
  assert.ok(textLayer.includes("display_text.as_bytes()"));
  assert.ok(textLayer.includes("line_spacing={line_spacing}"));
  assert.ok(textLayer.includes("y_align=font"));
});

test("E3: wide digit, symbol and bold caption lines stay inside the 82% safe-area budget", () => {
  // Measured advances (em) across bundled Pretendard Regular/SemiBold/
  // ExtraBold (CSS weight 700 resolves to ExtraBold) and Noto Sans CJK.
  // A 42px caption has 0.82*1920 - 0.48*42 = 1554.24px of text budget.
  const textBudgetPx = 1554.24;
  const measured = (ch: string): number => {
    if (ch === "1") return 0.521;
    if (ch === "J") return 0.558;
    if (ch === "~") return 0.662;
    if (ch === "W") return 1.027;
    if (ch === "%") return 0.992;
    if (ch === " ") return 0.251;
    return ch.charCodeAt(0) < 128 ? 0.7 : 0.92;
  };
  const assertFits = (label: string, wrapped: string) => {
    const widest = Math.max(
      ...wrapped.split("\n").map((line) => [...line].reduce((sum, ch) => sum + measured(ch), 0) * 42),
    );
    assert.ok(
      widest <= textBudgetPx,
      `${label} line is ${widest.toFixed(1)}px > ${textBudgetPx.toFixed(1)}px budget: ${JSON.stringify(wrapped)}`,
    );
  };

  const digits = model.wrapCaptionText("1".repeat(120), 42);
  assert.deepEqual(digits.split("\n").map((line) => line.length), [51, 51, 18]);
  assertFits("digits", digits);

  const jays = model.wrapCaptionText("J".repeat(80), 42);
  assert.equal(jays.split("\n").length, 2, "J is not a narrow glyph");
  assertFits("J", jays);

  const tildes = model.wrapCaptionText("~".repeat(100), 42);
  assert.equal(tildes.split("\n").length, 2);
  assertFits("tilde", tildes);

  const wide = model.wrapCaptionText("W".repeat(40), 42);
  assert.deepEqual(wide.split("\n").map((line) => line.length), [34, 6]);
  assertFits("W", wide);

  const percent = model.wrapCaptionText("%".repeat(40), 42);
  assert.equal(percent.split("\n").length, 2);
  assertFits("percent", percent);

  const koreanDigits = model.wrapCaptionText(`주문번호 ${"1".repeat(120)}`, 42);
  assertFits("korean+digits", koreanDigits);
});

test("E3: overlay and multiply blends keep RGB operands aligned with CSS", () => {
  assert.ok(preview.includes('multiply: "multiply"'));
  assert.ok(preview.includes('overlay: "overlay"'));
  assert.ok(preview.includes("mixBlendMode: BLEND[clip.blend]"));

  const blendStart = studioRs.indexOf("fn overlay_layer(");
  const blendEnd = studioRs.indexOf("fn opacity_chain(", blendStart);
  assert.ok(blendStart >= 0 && blendEnd > blendStart);
  const blendLayer = studioRs.slice(blendStart, blendEnd);
  // FFmpeg blend's #0 is A/top and #1 is B/bottom; CSS overlay tests the
  // backdrop, so the canvas must remain the first operand and both inputs
  // must stay full-resolution planar RGB instead of the default yuv420 path.
  assert.ok(studioRs.includes("format=gbrap[canvas0]"));
  assert.ok(blendLayer.includes("overlay=format=gbrp:"));
  assert.ok(blendLayer.includes("format=gbrap"));
  assert.ok(blendLayer.includes("split=2[{full}][{full_mask}]"));
  assert.ok(blendLayer.includes("alphaextract,format=gray,format=gbrap"));
  assert.ok(blendLayer.includes("[{base}][{full}]blend="));
  assert.ok(blendLayer.includes("c0_mode={mode}:c1_mode={mode}:c2_mode={mode}:c3_mode=lighten"));
  assert.ok(blendLayer.includes("maskedmerge=planes=15"));
});

/* ───────────────────────── E2: low-spec primitives ───────────────────────── */

test("E2: transport clock keeps 60 Hz playhead ticks outside React state", () => {
  const clock = createPlayheadClock(0);
  let wakeups = 0;
  const off = clock.subscribe(() => { wakeups += 1; });
  clock.set(0);
  assert.equal(wakeups, 0, "identical time must not wake subscribers");
  clock.set(0.016);
  clock.set(0.032);
  assert.equal(clock.get(), 0.032);
  assert.equal(wakeups, 2);
  off();
  clock.set(1);
  assert.equal(wakeups, 2, "unsubscribed listeners are dropped");
  assert.equal(clock.get(), 1);
});

test("E2: occlusion culling skips fully covered preview layers conservatively", () => {
  const stress = model.createStressProject(64, 4);
  const stressAssets = Object.fromEntries(stress.assets.map((asset) => [asset.id, asset]));
  const allActive = model.visualClipsAt(stress, 0.7);
  const visible = model.visiblePreviewClipsAt(stress, 0.7, stressAssets, {});
  assert.ok(allActive.length >= 40, `expected dense stress stack, got ${allActive.length}`);
  assert.equal(visible.length, 1, "only the top opaque full-frame video should mount");
  assert.deepEqual(visible.map((item) => item.clip.id), ["stress-c-0-0"]);

  let project = model.createBlankProject("cull");
  project = model.addTrack(project, "video");
  const videos = project.tracks.filter((track) => track.kind === "video");
  const upperTrack = videos[0];
  const lowerTrack = videos[1];
  project = model.addClip(project, lowerTrack.id, model.blankClip({ id: "lower-cull", start: 0, duration: 5 }));
  project = model.addClip(project, upperTrack.id, model.blankClip({ id: "upper-cull", start: 0, duration: 5 }));
  assert.deepEqual(
    model.visiblePreviewClipsAt(project, 1, {}, {}).map((item) => item.clip.id),
    ["upper-cull"],
    "opaque normal-blend full-frame video hides the lower track",
  );

  const retainsLower = (patch: Partial<ReturnType<typeof model.blankClip>>) => {
    const next = model.updateClip(project, "upper-cull", patch);
    return model.visiblePreviewClipsAt(next, 1, {}, {}).map((item) => item.clip.id);
  };
  assert.deepEqual(retainsLower({ opacity: 0.5 }), ["lower-cull", "upper-cull"]);
  assert.deepEqual(retainsLower({ scale: 0.5 }), ["lower-cull", "upper-cull"]);
  assert.deepEqual(retainsLower({ blend: "screen" }), ["lower-cull", "upper-cull"]);
  assert.deepEqual(
    retainsLower({ chromaKey: { enabled: true, color: "#00FF00", similarity: 0.28, blend: 0.08 } }),
    ["lower-cull", "upper-cull"],
  );
  assert.deepEqual(
    retainsLower({
      keyframes: [{ id: "k", at: 0, posX: 0, posY: 0, scale: 1, rotation: 0, opacity: 0.4, easing: "linear" }],
    }),
    ["lower-cull", "upper-cull"],
  );

  const oddVideo = model.updateClip(project, "upper-cull", { assetId: "odd-video" });
  const videoAsset = { id: "odd-video", name: "square.mp4", kind: "video" as const, path: "/mock/square.mp4", durationSec: 10, width: 1080, height: 1080, fps: 30, hasAudio: false, sizeBytes: 1 };
  assert.deepEqual(
    model.visiblePreviewClipsAt(oddVideo, 1, { "odd-video": videoAsset }, { "odd-video": "mock://square" }).map((item) => item.clip.id),
    ["lower-cull", "upper-cull"],
    "contain-fitted video with a different aspect must not occlude lower layers",
  );
  assert.deepEqual(
    model.visiblePreviewClipsAt(model.updateClip(oddVideo, "upper-cull", { fit: "cover" }), 1, { "odd-video": videoAsset }, { "odd-video": "mock://square" }).map((item) => item.clip.id),
    ["upper-cull"],
    "cover-fitted video fills the stage and may occlude lower layers",
  );
  const alphaImage = model.updateClip(project, "upper-cull", { kind: "image", assetId: "alpha-image" });
  const imageAsset = { ...videoAsset, id: "alpha-image", name: "badge.png", kind: "image" as const, path: "/mock/badge.png" };
  assert.deepEqual(
    model.visiblePreviewClipsAt(alphaImage, 1, { "alpha-image": imageAsset }, { "alpha-image": "mock://badge" }).map((item) => item.clip.id),
    ["lower-cull", "upper-cull"],
    "images with preview URLs may carry alpha and must not occlude",
  );
  const alphaVideo = model.updateClip(project, "upper-cull", { assetId: "alpha-video" });
  const webmAsset = { ...videoAsset, id: "alpha-video", name: "overlay.webm", path: "/mock/overlay.webm" };
  assert.deepEqual(
    model.visiblePreviewClipsAt(alphaVideo, 1, { "alpha-video": webmAsset }, { "alpha-video": "mock://overlay" }).map((item) => item.clip.id),
    ["lower-cull", "upper-cull"],
    "WebM/MOV overlays may carry alpha and must not occlude",
  );
});

test("E2: occlusion culling keeps lower layers when asset dimensions or path are unknown", () => {
  let project = model.createBlankProject("cull-guard");
  project = model.addTrack(project, "video");
  const videos = project.tracks.filter((track) => track.kind === "video");
  const upperTrack = videos[0];
  const lowerTrack = videos[1];
  project = model.addClip(project, lowerTrack.id, model.blankClip({ id: "lower", start: 0, duration: 5 }));
  project = model.addClip(project, upperTrack.id, model.blankClip({ id: "upper", start: 0, duration: 5, assetId: "unknown" }));
  const base = {
    id: "unknown",
    name: "x.mp4",
    kind: "video" as const,
    path: "/mock/x.mp4",
    durationSec: 10,
    width: 1920,
    height: 1080,
    fps: 30,
    hasAudio: false,
    sizeBytes: 1,
  };
  const visible = (asset: typeof base) =>
    model.visiblePreviewClipsAt(project, 1, { unknown: asset }, { unknown: "mock://x" }).map((item) => item.clip.id);

  // NaN dimensions used to satisfy both the <= 0 and the aspect comparison and
  // culled every lower track even though the frame size is unknown.
  assert.deepEqual(visible({ ...base, width: Number.NaN, height: Number.NaN }), ["lower", "upper"]);
  assert.deepEqual(visible({ ...base, width: Number.POSITIVE_INFINITY }), ["lower", "upper"]);
  assert.deepEqual(visible({ ...base, height: 0 }), ["lower", "upper"]);
  // A record without a path used to throw on `toLowerCase()` during preview.
  assert.deepEqual(visible({ ...base, path: undefined as unknown as string }), ["lower", "upper"]);
  // A known 16:9 MP4 still occludes the lower track.
  assert.deepEqual(visible(base), ["upper"]);
});

test("E2: LRU cache bounds memory and reports hit/miss/eviction stats", () => {
  const lru = new cache.LruCache<string, number>(3);
  lru.set("a", 1);
  lru.set("b", 2);
  lru.set("c", 3);
  assert.equal(lru.get("a"), 1);
  assert.equal(lru.get("missing"), undefined);
  lru.set("d", 4); // evicts "b" (least recently used)
  assert.equal(lru.has("b"), false);
  assert.equal(lru.has("a"), true);
  const stats = lru.stats();
  assert.deepEqual(
    { size: stats.size, capacity: stats.capacity, hits: stats.hits, misses: stats.misses, evictions: stats.evictions },
    { size: 3, capacity: 3, hits: 1, misses: 1, evictions: 1 },
  );
  assert.ok(stats.utilization > 0.99);
  lru.clear();
  assert.equal(lru.stats().size, 0);
  assert.throws(() => new cache.LruCache<number, number>(0), RangeError);
});

test("E2: frame cache keys include preview scale, dedupes in-flight loads, peaks bounded", async () => {
  assert.equal(cache.studioFrameCache.lru.capacity, 128);
  const fc = new cache.FrameCache(2);
  const asset = { id: "asset-1" } as never;
  assert.notEqual(fc.key("asset-1", 1.04, 1920, 1), fc.key("asset-1", 1.04, 1920, 0.5));
  assert.equal(fc.key("asset-1", 1.02, 1920, 1), fc.key("asset-1", 1.04, 1920, 1), "0.1s buckets");
  assert.notEqual(fc.key("asset-1", 1.04, 1920, 1), fc.key("asset-1", 1.06, 1920, 1));
  let calls = 0;
  let release!: (v: string) => void;
  const loader = () =>
    new Promise<string>((resolve) => {
      calls++;
      release = resolve;
    });
  const p1 = fc.getOrLoad(asset, 2, 1920, 1, loader);
  const p2 = fc.getOrLoad(asset, 2, 1920, 1, loader);
  release("frame://1");
  assert.equal(await p1, "frame://1");
  assert.equal(await p2, "frame://1");
  assert.equal(calls, 1, "in-flight request should be de-duplicated");
  // second lookup hits the LRU, no new request
  assert.equal(await fc.getOrLoad(asset, 2, 1920, 1, loader), "frame://1");
  assert.equal(calls, 1);
  const peaks = new cache.PeakCache();
  for (let i = 0; i < 30; i++) peaks.set(`a${i}`, [i]);
  assert.equal(peaks.lru.stats().size, 24, "peaks cache is bounded");
  assert.equal(peaks.get("a0"), undefined, "oldest peaks evicted");
  assert.deepEqual(peaks.get("a29"), [29]);
});

test("E2: proxy cost ladder, timeline virtualization and frame meter", () => {
  assert.equal(cache.chooseProxyHeight({ kind: "video", height: 1080 }, true, 1), 480);
  assert.equal(cache.chooseProxyHeight({ kind: "video", height: 1080 }, false, 0.25), 480);
  assert.equal(cache.chooseProxyHeight({ kind: "video", height: 1080 }, false, 0.5), 720);
  assert.equal(cache.chooseProxyHeight({ kind: "video", height: 1080 }, false, 1), 720);
  assert.equal(cache.chooseProxyHeight({ kind: "audio", height: 0 }, false, 1), 480);

  const win = cache.virtualTrackWindow(0, 480, 36, 64, 2);
  assert.ok(win.rendered <= 20, `only a viewport window should render, got ${win.rendered}/64`);
  assert.equal(win.total, 64);
  assert.equal(win.start, 0);
  const mid = cache.virtualTrackWindow(36 * 40, 480, 36, 64, 2);
  assert.ok(mid.start >= 38 && mid.end <= 64 && mid.rendered <= 20);

  const clips = Array.from({ length: 220 }, (_, i) =>
    model.blankClip({ id: `c${i}`, start: i * 2, duration: 1.5 }),
  );
  const culled = cache.virtualClipWindow(clips, 100, 120, 2);
  assert.ok(culled.length > 0 && culled.length < 30, `clip culling failed: ${culled.length}`);

  // A one hour timeline (3602 s) has 3602 ticks at max zoom; only the visible
  // window may mount, otherwise every scroll/zoom re-renders thousands of spans.
  const rulerWide = cache.virtualRulerTicks(0, 27, 1, 3602, 2);
  assert.ok(rulerWide.length > 0 && rulerWide.length <= 32, `ruler ticks must be viewport-culled, got ${rulerWide.length}`);
  assert.equal(rulerWide[0].at, 0);
  assert.equal(rulerWide[0].major, true);
  const rulerFar = cache.virtualRulerTicks(3590, 3602, 1, 3602, 2);
  assert.ok(rulerFar.length > 0 && rulerFar.length <= 20);
  assert.ok(rulerFar.every((t) => t.at >= 3588 && t.at <= 3602));
  const rulerDefault = cache.virtualRulerTicks(1200, 1227, 2, 3602, 2);
  assert.ok(rulerDefault.length <= 20);
  assert.ok(rulerDefault.every((t) => t.at % 2 === 0 && t.at >= 1198 && t.at <= 1230));
  assert.ok(rulerDefault.some((t) => t.major && t.at % 10 === 0));
  assert.equal(cache.virtualRulerTicks(0, 10, 2, 0).length, 0);
  assert.ok(timeline.includes("virtualRulerTicks(viewStart, viewEnd, tickStep, laneLength, 2)"));
  assert.ok(!timeline.includes("tickCount"));

  const meter = new cache.FrameMeter(4);
  [0, 16, 32, 48, 64, 80].forEach((t) => meter.tick(t));
  const summary = meter.summary();
  assert.equal(summary.frames, 4);
  assert.ok(summary.fps > 55 && summary.fps < 70);
  assert.ok(summary.meanMs > 0 && summary.p95Ms >= summary.p50Ms);
});

test("E2: horizontal clip culling keeps clips when layout bounds are non-finite", () => {
  const clips = Array.from({ length: 30 }, (_, i) =>
    model.blankClip({ id: `clip-${i}`, start: i * 10, duration: 5 }),
  );
  const visible = cache.virtualClipWindow(clips, 100, 120, 2);
  assert.ok(visible.length > 0 && visible.length < clips.length, "finite windows must still cull");

  // Non-finite viewport bounds used to produce NaN comparisons and return [].
  for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
    assert.equal(cache.virtualClipWindow(clips, bad, 120, 2).length, clips.length);
    assert.equal(cache.virtualClipWindow(clips, 100, bad, 2).length, clips.length);
    assert.equal(cache.virtualClipWindow(clips, bad, bad, 2).length, clips.length);
  }
  // Invalid/negative overscan must not shrink the window past visible clips.
  assert.equal(cache.virtualClipWindow(clips, 100, 120, Number.NaN).length, visible.length);
  assert.ok(cache.virtualClipWindow(clips, 100, 120, -20).length >= cache.virtualClipWindow(clips, 100, 120, 0).length);
  // Reversed bounds are treated as the same span instead of dropping everything.
  assert.equal(cache.virtualClipWindow(clips, 120, 100, 2).length, visible.length);
});

test("E2b: timeline virtual window survives non-finite layout reads", () => {
  // Layout reads can briefly be NaN/Infinity (detached scroller, zero-size
  // element). A non-finite window used to poison start/end with NaN, so
  // `tracks.slice(NaN, NaN)` mounted no rows at all.
  for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
    const guard = cache.virtualTrackWindow(bad, 480, 36, 64, 2);
    assert.ok(Number.isFinite(guard.start) && Number.isFinite(guard.end), `window must stay finite for ${bad}`);
    assert.equal(guard.total, 64);
    assert.equal(guard.rendered, guard.end - guard.start);
    assert.ok(guard.start >= 0 && guard.end <= 64 && guard.rendered > 0 && guard.rendered <= 20);
  }
  assert.deepEqual(cache.virtualTrackWindow(0, Number.NaN, 36, 64, 2), { start: 0, end: 0, rendered: 0, total: 64 });
  assert.deepEqual(cache.virtualTrackWindow(0, Number.POSITIVE_INFINITY, 36, 64, 2), { start: 0, end: 0, rendered: 0, total: 64 });
  assert.deepEqual(cache.virtualTrackWindow(0, 480, 36, Number.NaN, 2), { start: 0, end: 0, rendered: 0, total: 0 });
  // Negative/NaN overscan must not slide the window past rows that are on screen.
  const negativeOverscan = cache.virtualTrackWindow(36 * 10, 480, 36, 64, -5);
  assert.equal(negativeOverscan.start, 10);
  assert.equal(negativeOverscan.end, 24);
  assert.equal(negativeOverscan.rendered, 14);
  assert.equal(cache.virtualTrackWindow(36 * 10, 480, 36, 64, Number.NaN).start, 10);
  // visibleTrackRange (the screen helper) inherits the same guard.
  assert.deepEqual(
    cache.visibleTrackRange(new Array(64), {
      scrollTop: Number.NaN,
      scrollLeft: 0,
      width: 800,
      height: 480,
      pixelsPerSecond: 80,
      rowHeight: 36,
    }),
    { start: 0, end: 16, rendered: 16, total: 64 },
  );
});

test("E2c: timeline vertical scroll reuses frame/peak caches and keeps row DOM small", async () => {
  // FrameCache.peek lets a remounted row paint its thumbnail in the first
  // render; it must not advance LRU hit/miss statistics like a lookup does.
  const frames = new cache.FrameCache(4);
  const asset = { id: "asset-scroll" } as StudioAsset;
  let frameLoads = 0;
  assert.equal(frames.peek(asset, 1.25, 180, 1), undefined);
  await frames.getOrLoad(asset, 1.25, 180, 1, async () => {
    frameLoads++;
    return "thumb://scroll";
  });
  const stats = frames.lru.stats();
  assert.equal(frames.peek(asset, 1.25, 180, 1), "thumb://scroll");
  assert.deepEqual(frames.lru.stats(), stats, "peek must be a non-mutating render-time read");
  assert.equal(frameLoads, 1);

  // Four clips on one audio track mount together and all ask for peaks; only
  // one decode may run, and empty buckets must not poison the cache.
  const peaks = new cache.PeakCache();
  let peakLoads = 0;
  const load = () => {
    peakLoads++;
    return new Promise<number[]>((resolve) => setTimeout(() => resolve([0.2, 0.8]), 5));
  };
  const [a, b, c] = await Promise.all([
    peaks.load("audio-scroll", load),
    peaks.load("audio-scroll", load),
    peaks.load("audio-scroll", load),
  ]);
  assert.equal(peakLoads, 1, "concurrent clips must share one waveform decode");
  assert.deepEqual(a, [0.2, 0.8]);
  assert.equal(b, a);
  assert.equal(c, a);
  assert.equal(peaks.peek("audio-scroll"), a);
  assert.equal(await peaks.load("audio-scroll", load), a);
  assert.equal(peakLoads, 1);
  assert.deepEqual(await peaks.load("audio-empty", async () => []), []);
  assert.equal(peaks.peek("audio-empty"), undefined);

  // Row DOM: the waveform is one SVG path instead of 44 <i> bars, laneLength
  // is passed in instead of rescanning every clip per row, and a scroll frame
  // whose virtual row slice did not change must not re-render the timeline.
  const rowSource = timeline.slice(
    timeline.indexOf("const TrackRow = memo"),
    timeline.indexOf("export interface StudioTimelineProps"),
  );
  assert.ok(rowSource.includes("laneLength,"), "TrackRow must receive the shared lane length");
  assert.ok(!rowSource.includes("timelineLength("), "TrackRow must not rescan the project per row");
  assert.ok(timeline.includes("laneLength={laneLength}"));
  assert.ok(!timeline.includes("bars.map"), "44 waveform <i> bars must not be recreated per clip mount");
  assert.ok(timeline.includes('<svg className="studio-wave" viewBox="0 0 175 100" preserveAspectRatio="none" aria-hidden>'));
  assert.ok(timeline.includes("studioFrameCache.peek("));
  assert.ok(timeline.includes("studioPeakCache.load("));
  assert.ok(timeline.includes("const laneLength = useMemo(() => timelineLength(project, 12), [project]);"));
  assert.ok(timeline.includes("before.start === after.start && before.end === after.end"));
  assert.ok(source("src/components/Icon.tsx").includes("export const Icon = memo(function Icon("));
  assert.ok(!studioCss.includes(".studio-wave i"), "removed waveform bar nodes must not keep dead CSS");
});

test("E2d: frame scheduler debounces scroll/scrub and drops cancelled decodes", async () => {
  const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
  const starts: number[] = [];
  let active = 0;
  let peak = 0;
  const makeTask = (scheduler: InstanceType<typeof cache.FrameRequestScheduler>) =>
    scheduler.schedule(async () => {
      starts.push(Date.now());
      active++;
      peak = Math.max(peak, active);
      await sleep(12);
      active--;
    });

  // A scroll stream extends one quiet window; a request cancelled while held
  // (row unmounted or clip left the viewport) must never reach the decoder.
  const scrollQueue = new cache.FrameRequestScheduler({ concurrency: 2, gapMs: 8, idleMs: 25 });
  scrollQueue.hold("scroll", 25);
  const cancelStale = makeTask(scrollQueue);
  const liveTasks = [makeTask(scrollQueue), makeTask(scrollQueue), makeTask(scrollQueue)];
  cancelStale();
  await sleep(15);
  scrollQueue.hold("scroll", 25);
  await sleep(15);
  assert.equal(starts.length, 0, "continued scroll must keep extending the idle debounce");
  await sleep(120);
  assert.equal(starts.length, 3, "only live visible requests may run after the scroll settles");
  assert.equal(liveTasks.length, 3);
  assert.ok(peak <= 2, `frame decode concurrency cap exceeded: ${peak}`);
  for (let i = 1; i < starts.length; i++) {
    assert.ok(starts[i] - starts[i - 1] >= 4, "frame decodes must be spaced by the configured gap");
  }

  // Ruler scrubbing holds an explicit lock and only resumes after the idle
  // debounce following pointer-up. An overlapping scroll hold stays independent.
  const scrubQueue = new cache.FrameRequestScheduler({ concurrency: 1, gapMs: 0, idleMs: 25 });
  let scrubRuns = 0;
  scrubQueue.hold("scrub");
  scrubQueue.hold("scroll", 15);
  scrubQueue.schedule(() => {
    scrubRuns++;
  });
  await sleep(35);
  assert.equal(scrubRuns, 0, "the active scrub hold must outlast the overlapping scroll timer");
  scrubQueue.release("scrub");
  await sleep(10);
  assert.equal(scrubRuns, 0, "scrub release must debounce before starting queued frames");
  await sleep(60);
  assert.equal(scrubRuns, 1);

  // Timeline unmount clears queued work before an in-flight scroll/scrub timer
  // could start it.
  const unmountQueue = new cache.FrameRequestScheduler({ concurrency: 1, gapMs: 0, idleMs: 10 });
  let staleRuns = 0;
  unmountQueue.hold("scrub");
  unmountQueue.schedule(() => {
    staleRuns++;
  });
  unmountQueue.clear();
  unmountQueue.release("scrub");
  await sleep(35);
  assert.equal(staleRuns, 0, "clear() must discard queued stale decodes on unmount");

  // A gate keeps overscan requests dormant without React churn. Once the clip
  // enters the viewport, the next idle cycle re-evaluates and runs it; a
  // cancelled deferred task is discarded from both queues.
  const gateQueue = new cache.FrameRequestScheduler({ concurrency: 1, gapMs: 0, idleMs: 10 });
  let visible = false;
  let gateRuns = 0;
  const cancelDeferred = gateQueue.schedule(() => {
    gateRuns += 100;
  }, () => visible);
  gateQueue.schedule(() => {
    gateRuns++;
  }, () => visible);
  await sleep(15);
  assert.equal(gateRuns, 0, "a false gate must park the request instead of decoding");
  cancelDeferred();
  visible = true;
  gateQueue.wake();
  await sleep(20);
  assert.equal(gateRuns, 1, "wake() must re-evaluate parked gates after a zoom/resize");
  let laterVisible = false;
  gateQueue.schedule(() => {
    gateRuns += 10;
  }, () => laterVisible);
  await sleep(15);
  laterVisible = true;
  gateQueue.hold("scroll", 10);
  await sleep(40);
  assert.equal(gateRuns, 11, "the next scroll idle cycle must re-evaluate deferred gates");
});

test("E2e: timeline defers frame decodes during scroll/scrub and cancels off-screen work", () => {
  const hook = timeline.slice(timeline.indexOf("function useFrameThumb"), timeline.indexOf("function Waveform"));
  assert.ok(hook.includes("rowIndex: number"));
  assert.ok(hook.includes("viewport: { current: ThumbViewport }"));
  assert.ok(hook.includes("scheduler: FrameRequestScheduler"));
  assert.ok(hook.includes("const inViewport = () => {"), "visibility must be gated at execution, not via a render prop");
  assert.ok(hook.includes("const cancel = scheduler.schedule("));
  assert.ok(hook.includes("inViewport,"));
  assert.ok(hook.includes("live = false;"));
  assert.ok(hook.includes("cancel();"));
  assert.ok(hook.includes("if (live) setUrl(next);"));
  assert.ok(!/void studioFrameCache\s*\.getOrLoad/.test(hook), "useFrameThumb must not bypass the scheduler");

  assert.ok(timeline.includes("new FrameRequestScheduler({"));
  assert.ok(timeline.includes("concurrency: THUMB_DECODE_CONCURRENCY"));
  assert.ok(timeline.includes("gapMs: THUMB_DECODE_GAP_MS"));
  assert.ok(timeline.includes("idleMs: THUMB_IDLE_MS"));
  assert.ok(timeline.includes('thumbScheduler.hold("scroll", THUMB_IDLE_MS)'));
  assert.ok(timeline.includes('thumbScheduler.hold("scrub")'));
  assert.ok(timeline.includes('thumbScheduler.release("scrub")'));
  assert.ok(timeline.includes("thumbScheduler.clear()"));
  assert.ok(timeline.includes("thumbScheduler.wake();"));
  assert.ok(timeline.includes("thumbViewportRef.current.top = el.scrollTop;"));
  assert.ok(timeline.includes("thumbViewportRef.current.left = el.scrollLeft;"));
  assert.ok(timeline.includes("thumbViewport={thumbViewportRef}"));
  assert.ok(timeline.includes("thumbRowIndex={index}"));
  assert.ok(!timeline.includes("thumbVisible"), "scroll frames must not re-render rows for thumbnail visibility");
  assert.ok(timeline.includes("onLostPointerCapture={endScrub}"));
});

/* ───────────────────────── E4: export presets ───────────────────────── */

test("E4: universal export presets — YouTube 1080p/4K60, Shorts 9:16, Discord 8/25MB, Clip SNS", () => {
  const byId = new Map(model.EXPORT_PRESETS.map((p) => [p.id, p]));
  const yt1080 = byId.get("youtube-1080p60")!;
  assert.deepEqual([yt1080.width, yt1080.height, yt1080.fps], [1920, 1080, 60]);
  const yt4k = byId.get("youtube-4k60")!;
  assert.deepEqual([yt4k.width, yt4k.height, yt4k.fps], [3840, 2160, 60]);
  const shorts = byId.get("shorts-9x16")!;
  assert.deepEqual([shorts.width, shorts.height, shorts.aspect, shorts.backgroundBlur], [1080, 1920, "9:16", true]);
  const d8 = byId.get("discord-8mb")!;
  assert.equal(d8.capMb, 8);
  const d25 = byId.get("discord-25mb")!;
  assert.equal(d25.capMb, 25);
  const sns = byId.get("clip-sns")!;
  assert.equal(sns.capMb, 300);
  assert.equal(sns.target, "sns");

  let project = model.createProjectFromClip({
    id: "clip",
    path: "/media/clip.mp4",
    durationSec: 10,
  });
  const req1080 = model.presetToRenderRequest(project, "youtube-1080p60", undefined, "/out/yt.mp4");
  assert.deepEqual([req1080.width, req1080.height, req1080.fps, req1080.capMb], [1920, 1080, 60, null]);
  assert.equal(req1080.destination, "/out/yt.mp4");
  const req8 = model.presetToRenderRequest(project, "discord-8mb");
  assert.equal(req8.capMb, 8);
  const req25 = model.presetToRenderRequest(project, "discord-25mb");
  assert.equal(req25.capMb, 25);
  const reqSns = model.presetToRenderRequest(project, "clip-sns");
  assert.equal(reqSns.capMb, 300);
  assert.equal(reqSns.preset, "clip-sns");
  // codec override for HEVC / AV1
  assert.equal(model.presetToRenderRequest(project, "youtube-1080p60", "hevc").codec, "hevc");
  assert.equal(model.presetToRenderRequest(project, "youtube-1080p60", "av1").codec, "av1");
  // Shorts preset applies background blur to universal visual clips in the render copy only.
  const reqShorts = model.presetToRenderRequest(project, "shorts-9x16");
  assert.equal(reqShorts.width, 1080);
  assert.equal(reqShorts.height, 1920);
  const blurred = reqShorts.project.tracks.flatMap((t) => t.clips).filter((c) => c.backgroundBlur);
  assert.ok(blurred.length >= 1, "shorts preset must enable background blur on rendered clips");
  const original = project.tracks.flatMap((t) => t.clips).filter((c) => c.backgroundBlur);
  assert.equal(original.length, 0, "preset conversion must not mutate the source project");
  // all three codecs are selectable in the UI
  for (const codec of ["h264", "hevc", "av1"]) assert.ok(clipStudio.includes(`value="${codec}"`));
});

test("E4: local export preset inherits the live project resolution, fps and aspect", () => {
  const vertical = model.createBlankProject("vertical-local");
  vertical.width = 1080;
  vertical.height = 1920;
  vertical.fps = 30;
  vertical.aspect = "9:16";

  const resolved = model.resolveExportPreset(vertical, "local");
  assert.deepEqual(
    [resolved.id, resolved.width, resolved.height, resolved.fps, resolved.aspect],
    ["local", 1080, 1920, 30, "9:16"],
  );
  const req = model.presetToRenderRequest(vertical, "local");
  assert.deepEqual([req.width, req.height, req.fps, req.preset], [1080, 1920, 30, "local"]);
  assert.deepEqual(
    [req.project.width, req.project.height, req.project.fps, req.project.aspect],
    [1080, 1920, 30, "9:16"],
  );
  assert.equal(req.capMb, null);
  assert.equal(req.bitrateKbps, 12_000);
  // Preset conversion still works on a clone and never mutates the live project.
  assert.deepEqual(
    [vertical.width, vertical.height, vertical.fps, vertical.aspect],
    [1080, 1920, 30, "9:16"],
  );
  // Explicit platform presets keep their fixed delivery geometry even when the
  // project is vertical; only the local preset promises the live project settings.
  const yt = model.presetToRenderRequest(vertical, "youtube-1080p60");
  assert.deepEqual([yt.width, yt.height, yt.fps, yt.project.aspect], [1920, 1080, 60, "16:9"]);
  const shorts = model.presetToRenderRequest(vertical, "shorts-9x16");
  assert.deepEqual([shorts.width, shorts.height, shorts.fps, shorts.project.aspect], [1080, 1920, 60, "9:16"]);
  const discord = model.presetToRenderRequest(vertical, "discord-8mb");
  assert.deepEqual([discord.width, discord.height, discord.fps], [1280, 720, 30]);
  // The export dialog must display the same effective geometry it will send.
  assert.ok(clipStudio.includes("const preset = resolveExportPreset(project, presetId);"));
  assert.ok(clipStudio.includes("import {\n  EXPORT_PRESETS,") && clipStudio.includes("resolveExportPreset"));
});

/* ───────────────────────── Rust render contract ───────────────────────── */

test("E4: in-flight export can be cancelled and discard partial scratch artifacts", () => {
  const section = bindings.slice(
    bindings.indexOf("// studio —"),
    bindings.indexOf("// event subscription"),
  );
  assert.match(section, /studio_render_cancel\(renderId: string\): Promise<void>/);
  assert.match(tauri, /studio_render_cancel = \(renderId: string\)/);
  assert.match(mock, /studioRenderCancels = new Map<string, boolean>/);
  assert.match(mock, /if \(this\.studioRenderCancels\.get\(cancelId\)\) throw new Error\("render cancelled"\)/);
  assert.match(mock, /async studio_render_cancel\(renderId: string\)/);
  assert.match(clipStudio, /const renderId = uid\("render"\)/);
  assert.match(clipStudio, /core\.studio_render_cancel\(activeRenderId\)/);
  assert.match(clipStudio, /renderCancelling/);
  assert.match(clipStudio, /renderCancelled/);
  assert.match(clipStudio, /\{running \? \([\s\S]*?studio\.renderCancel/);
  assert.doesNotMatch(
    clipStudio,
    /<Button variant="ghost" disabled=\{running\} onClick=\{onClose\}>\{t\("studio\.cancel"\)\}<\/Button>/,
    "the only modal escape must not be disabled during a long render",
  );
  assert.match(studioRs, /pub async fn studio_render_cancel\(render_id: String\)/);
  assert.match(studioRs, /struct RenderScratchGuard/);
  assert.match(studioRs, /scratch\.track_output\(&temp_output\)/);
  assert.match(studioRs, /wait_for_cancel/);
  assert.match(studioRs, /Err\(Error::Cancelled\)/);
  assert.match(studioRs, /scratch\.disarm\(\)/);
});

test("Rust render: filter_complex_script, GPU-first + low priority + 2-pass size caps", () => {
  assert.match(studioRs, /filter_complex_script/);
  assert.match(studioRs, /-filter_threads|filter_threads/);
  assert.match(studioRs, /Libx264|libx264/);
  assert.match(studioRs, /libx265/);
  assert.match(studioRs, /libaom-av1/);
  assert.match(studioRs, /nvenc|qsv|amf|videotoolbox/);
  assert.match(studioRs, /h264_vaapi/);
  assert.match(studioRs, /format=nv12,hwupload/);
  // GPU-first also applies to size-capped exports (single-pass VBR + cap feedback).
  assert.doesNotMatch(studioRs, /if !capped/);
  assert.match(studioRs, /shrink_rate_for_cap/);
  // Caps that cannot fit the timeline at the 80 kbps floor fail before encoding.
  assert.match(studioRs, /cap_video_budget_kbps/);
  assert.match(studioRs, /gpu/);
  assert.match(studioRs, /two_pass|passes|pass_log/);
  assert.match(studioRs, /cap_mb/);
  assert.match(studioRs, /-nostdin/);
  assert.match(studioRs, /background|setpriority|priority/i);
  assert.match(studioRs, /480/);
  assert.match(studioRs, /720/);
  assert.match(studioRs, /peaks/);
  assert.match(studioRs, /proxy/);
});

test("Rust render: every universal effect has a real FFmpeg filter path", () => {
  for (const needle of [
    "chromakey=",
    "zoompan=z=",
    "sendcmd=f=opacity-",
    "rotate=angle=",
    "colorbalance=",
    "boxblur={}:2",
    "maskedmerge=planes=15",
    "alphaextract,format=gray,format=gbrap",
    "c3_mode=lighten",
    "drawtext=",
    "AUDIO_DUCKING_GAIN",
    "AUDIO_NORMALIZE_TARGET_PEAK",
    "AUDIO_MIX_CEILING",
    "AUDIO_AAC_TRUE_PEAK_TARGET_DB",
    "compute_aac_audio_trim(",
    "audio_limiter_expr",
    "AUDIO_LIMITER_OVERSAMPLE_RATE",
    "aresample={AUDIO_LIMITER_OVERSAMPLE_RATE},aeval=exprs=",
    "aeval=exprs=",
    "audio_duck_exprs(",
    "if(gte(n,",
    "volume={gain:.4}",
    "atempo=",
    "afade=t=in",
    "afade=t=out",
    "adelay=",
    "apad=whole_dur=",
    "aresample=48000",
  ]) {
    assert.ok(studioRs.includes(needle), `studio.rs missing FFmpeg effect: ${needle}`);
  }
  // Blend modes must be localised by alpha mask (not a global tint).
  assert.match(studioRs, /alphaextract/);
  assert.match(studioRs, /maskedmerge/);
});

test("Rust: destination validation and media registry reject escapes", () => {
  assert.match(studioRs, /fn validate_destination/);
  assert.match(studioRs, /renders_dir/);
  assert.match(studioRs, /canonicalize/);
  assert.match(studioRs, /VIDEO_EXTENSIONS/);
  assert.match(studioRs, /IMAGE_EXTENSIONS/);
  assert.match(studioRs, /AUDIO_EXTENSIONS/);
  assert.match(studioRs, /replace\('\\\\', "\/"\)/);
});

/* ───────────────────────── i18n + theming ───────────────────────── */

test("i18n: every Studio key exists in both Korean and English with identical shape", () => {
  const enFlat = flatten((en as Record<string, unknown>).studio, "studio");
  const koFlat = flatten((ko as Record<string, unknown>).studio, "studio");
  const enKeys = Object.keys(enFlat).sort();
  const koKeys = Object.keys(koFlat).sort();
  assert.ok(enKeys.length > 120, `expected a full Studio dictionary, got ${enKeys.length} keys`);
  assert.deepEqual(koKeys, enKeys, "ko/en studio dictionaries drifted");
  for (const key of enKeys) {
    assert.ok(enFlat[key].trim().length > 0, `${key} is empty in en`);
    assert.ok(koFlat[key].trim().length > 0, `${key} is empty in ko`);
  }
  for (const required of [
    "studio.open",
    "studio.title",
    "studio.mediaBin",
    "studio.import",
    "studio.projects",
    "studio.newProject",
    "studio.recoveryTitle",
    "studio.export",
    "studio.trackVideo",
    "studio.trackOverlay",
    "studio.trackText",
    "studio.trackSticker",
    "studio.trackAudio",
    "studio.lowSpec",
    "studio.fade",
    "studio.previewScale",
    "studio.split",
    "studio.snap",
    "studio.crossfade",
    "studio.rippleDelete",
  ]) {
    assert.ok(required in enFlat, `missing i18n key ${required}`);
  }
});

test("theme: studio.css carries explicit dark and light token sets", () => {
  assert.match(studioCss, /\[data-theme="dark"\] \.studio-shell/);
  assert.match(studioCss, /\.studio-shell \{/);
  // tokenised colours only — the shell background/foreground follow the theme
  assert.match(studioCss, /background: var\(--bg\)/);
  assert.match(studioCss, /color: var\(--text\)/);
  // focus-visible ring for keyboard accessibility (WCAG AA)
  assert.match(studioCss, /:focus-visible/);
  assert.match(studioCss, /min-height: 0/);
  // timeline rows have a fixed height so virtualization math stays exact
  assert.match(timeline, /const ROW_H = 48/);
  assert.match(timeline, /index \* ROW_H/);
  assert.match(studioCss, /\.studio-lane/);
});

test("E3: preview stage void matches the exporter canvas color in both themes", () => {
  // FFmpeg letterboxes contain-fit clips onto a fixed #070B1A canvas. The
  // stage behind the preview layer is the same letterbox surface, so its CSS
  // token must resolve to the Rust graph's canvas colour in both themes.
  const canvas = studioRs.match(/color=c=0x([0-9a-fA-F]{6}):s=\{\}x\{\}/);
  assert.ok(canvas, "FFmpeg render graph must declare its canvas colour");
  const expected = `#${canvas[1].toLowerCase()}`;
  const stageRule = studioCss.match(/\.studio-stage\s*\{([\s\S]*?)\}/);
  assert.ok(stageRule, ".studio-stage rule missing");
  assert.match(stageRule[1], /background:\s*var\(--studio-stage-void\)/);
  const darkStart = studioCss.indexOf('[data-theme="dark"] .studio-shell');
  assert.ok(darkStart > 0, "dark studio token block missing");
  const lightBlock = studioCss.slice(studioCss.indexOf(".studio-shell {"), darkStart);
  const darkBlock = studioCss.slice(darkStart);
  const token = (block: string) => block.match(/--studio-stage-void:\s*(#[0-9a-fA-F]{6})\s*;/)?.[1]?.toLowerCase();
  assert.equal(token(lightBlock), expected, `light stage void must match ${expected}`);
  assert.equal(token(darkBlock), expected, `dark stage void must match ${expected}`);
});

test("E3: WebKitGTK preview audio stays on the native element clock", () => {
  // WebKitGTK 2.54.3 (Tauri Linux webview) jumps currentTime ~1.3 s ahead and
  // then stalls at 2.042 s once the element is routed through
  // MediaElementAudioSourceNode, which collapses preview A/V sync.
  assert.equal(
    webAudioRouteKeepsMediaClock(
      "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/60.5 Safari/605.1.15",
    ),
    false,
  );
  // Chromium and macOS Safari keep the WebAudio gain graph (gain > 1).
  assert.equal(
    webAudioRouteKeepsMediaClock(
      "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/159.0.0.0 Safari/537.36",
    ),
    true,
  );
  assert.equal(
    webAudioRouteKeepsMediaClock(
      "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
    ),
    true,
  );
  assert.equal(webAudioRouteKeepsMediaClock(""), true);
  assert.ok(preview.includes("if (!webAudioRouteKeepsMediaClock()) return;"));
});

test("E3: 16x shuttle resyncs are not mistaken for timeline jumps", () => {
  // 4x clip speed x 4x shuttle = 16x source. One 60 Hz frame moves ~0.267 s,
  // and onSeeked/onLoadedMetadata resyncs land a few ms after the tick, so a
  // fixed 0.12 s jump window forced a seek on every resync (seek storm).
  assert.equal(previewSync.isPreviewTimelineJump({ target: 10.85, at: 1000 }, 11.12, 1005, 16), false);
  assert.equal(previewSync.isPreviewTimelineJump({ target: 10.85, at: 1000 }, 11.39, 1021, 16), false);
  assert.equal(previewSync.isPreviewTimelineJump({ target: 10.85, at: 1000 }, 11.12, 1005, -16), false);
  // A ruler click still overrides, even at 16x.
  assert.equal(previewSync.isPreviewTimelineJump({ target: 10.85, at: 1000 }, 13.5, 1016, 16), true);
  assert.equal(previewSync.isPreviewTimelineJump({ target: 20.0, at: 1000 }, 16.0, 1005, -16), true);
  // 1x thresholds are unchanged.
  assert.equal(previewSync.isPreviewTimelineJump({ target: 2, at: 1000 }, 2.016, 1016, 1), false);
  assert.equal(previewSync.isPreviewTimelineJump({ target: 2, at: 1000 }, 2.45, 1016, 1), true);
  assert.equal(previewSync.PREVIEW_TIMELINE_JUMP_RATE_SLACK, 0.05);
});

test("E1: studio time labels switch to H:MM:SS from one hour", () => {
  assert.equal(model.formatStudioTime(0), "0:00");
  assert.equal(model.formatStudioTime(59), "0:59");
  assert.equal(model.formatStudioTime(3599), "59:59");
  assert.equal(model.formatStudioTime(3600), "1:00:00");
  assert.equal(model.formatStudioTime(7325), "2:02:05");
  assert.equal(model.formatStudioTime(5.25, "hundredths", true), "00:05.25");
  assert.equal(model.formatStudioTime(3544, "hundredths", true), "59:04.00");
  assert.equal(model.formatStudioTime(3600, "hundredths", true), "1:00:00.00");
  assert.equal(model.formatStudioTime(3600.5, "tenths"), "1:00:00.5");
  assert.equal(model.formatStudioTime(3661.5, "hundredths", true), "1:01:01.50");
  assert.equal(model.formatStudioTime(-5), "0:00");
  assert.equal(model.formatStudioTime(Number.NaN), "0:00");
  // Ruler ticks and the transport timecode share the helper instead of
  // rendering "60:00" / "120:00" for hour-plus timelines. Position readouts
  // use one unpadded M:SS.xx / H:MM:SS.xx form across ruler, transport and
  // clip/marker metadata.
  assert.ok(preview.includes('formatStudioTime(sec, "hundredths")'));
  assert.ok(timeline.includes("formatStudioTime(tick.at)"));
  assert.ok(timeline.includes('formatStudioTime(playhead, "hundredths")'));
  assert.ok(!timeline.includes("Math.floor(tick.at / 60)"));
});

test("E1: hour-plus clip and marker readouts use H:MM:SS", () => {
  // Timeline positions, marker tooltips, the selection chip, the Inspector
  // start/end readout and the stage corner clock must share formatStudioTime
  // instead of leaking raw second counts such as "3725.00s" on hour timelines.
  assert.ok(
    timeline.includes(
      'aria-label={`${clip.name}, ${formatStudioTime(start, "hundredths")}–${formatStudioTime(start + duration, "hundredths")}`}',
    ),
  );
  assert.ok(timeline.includes('title={`${marker.label} · ${formatStudioTime(marker.time, "hundredths")}`}'));
  assert.ok(
    timeline.includes(
      'aria-label={`${t("studio.marker")} ${marker.label} ${formatStudioTime(marker.time, "hundredths")}`}',
    ),
  );
  assert.ok(timeline.includes('{formatStudioTime(selectedClip.clip.start, "hundredths")}'));
  assert.ok(inspector.includes('<span>{formatStudioTime(clip.start, "hundredths")}</span>'));
  assert.ok(inspector.includes('<span>{formatStudioTime(clip.start + clip.duration, "hundredths")}</span>'));
  assert.ok(preview.includes('studio-stage-corner-br num" aria-hidden>{formatStudioTime(playhead, "hundredths")}'));
  // Durations are lengths, not timeline positions, and stay in seconds.
  assert.ok(timeline.includes("<span>{duration.toFixed(2)}s</span>"));
  assert.ok(timeline.includes("{selectedClip.clip.duration.toFixed(2)}s"));
  assert.ok(!timeline.includes("marker.time.toFixed(2)"));
  assert.equal(model.formatStudioTime(3600, "hundredths"), "1:00:00.00");
  assert.equal(model.formatStudioTime(3725.25, "hundredths"), "1:02:05.25");
  assert.equal(model.formatStudioTime(3599.25, "hundredths"), "59:59.25");
});

test("E1: ruler, transport and clip meta share one canonical position timecode", () => {
  // Every timeline position uses the same M:SS.xx form below an hour and
  // H:MM:SS.xx from one hour. Clip lengths stay explicit seconds because they
  // are lengths, not positions.
  assert.equal(model.formatStudioTime(0, "hundredths"), "0:00.00");
  assert.equal(model.formatStudioTime(65.25, "hundredths"), "1:05.25");
  assert.equal(model.formatStudioTime(3599.99, "hundredths"), "59:59.99");
  assert.equal(model.formatStudioTime(3600, "hundredths"), "1:00:00.00");
  assert.ok(preview.includes('return formatStudioTime(sec, "hundredths");'));
  assert.ok(timeline.includes('formatStudioTime(playhead, "hundredths")'));
  assert.ok(
    timeline.includes(
      'title={`${formatStudioTime(start, "hundredths")}–${formatStudioTime(start + duration, "hundredths")}`}',
    ),
  );
  assert.ok(timeline.includes('{formatStudioTime(selectedClip.clip.start, "hundredths")}'));
  assert.ok(preview.includes('studio-stage-corner-br num" aria-hidden>{formatStudioTime(playhead, "hundredths")}'));
  assert.ok(!preview.includes('formatStudioTime(sec, "hundredths", true)'));
  assert.ok(!timeline.includes('formatStudioTime(playhead, "tenths")'));
  assert.ok(timeline.includes("<span>{duration.toFixed(2)}s</span>"));
  assert.ok(timeline.includes("{selectedClip.clip.duration.toFixed(2)}s"));
});

test("E1: studio timecode formatting stays compatible with studio-evidence parseTimecode", () => {
  const evidence = source("scripts/studio-evidence.mjs");
  assert.ok(evidence.includes("const parseTimecode = (text) => {"));
  assert.ok(evidence.includes('const m = /^(\\d+):(\\d+(?:\\.\\d+)?)$/.exec(text || "");'));
  const parse = (text: string) => {
    const m = /^(\d+):(\d+(?:\.\d+)?)$/.exec(text || "");
    return m ? Number(m[1]) * 60 + Number(m[2]) : NaN;
  };
  for (const sec of [0, 2.77, 59.99, 65.25, 3599.99]) {
    const text = model.formatStudioTime(sec, "hundredths");
    assert.ok(Math.abs(parse(text) - sec) < 0.006, `transport timecode ${text} must stay parseable`);
  }
});

test("E4: audio meter shows the no-signal floor when stopped and live gain while playing", () => {
  assert.deepEqual(model.audioMeterLevel(2, false), { gain: 0, percent: 0, db: null });
  assert.deepEqual(model.audioMeterLevel(0, true), { gain: 0, percent: 0, db: null });
  const live = model.audioMeterLevel(1.28, true);
  assert.equal(live.gain, 1.28);
  assert.equal(live.percent, 128);
  assert.ok(live.db !== null && Math.abs(live.db - 20 * Math.log10(1.28)) < 1e-9);
  assert.equal(model.audioMeterLevel(4, true).percent, 200, "gain meter caps at 200%");
  assert.deepEqual(model.audioMeterLevel(Number.NaN, true), { gain: 0, percent: 0, db: null });
  // UI wiring: stopped transport cannot render static clip gain as a live peak.
  assert.ok(preview.includes("audioMeterLevel(playing ? audioGainAt(project, playhead, assets, assetPeaks) : 0, playing)"));
  assert.ok(preview.includes('const dbText = meter.db === null ? "-inf" :'));
  assert.ok(preview.includes('const displayText = `${meter.percent}% / ${dbText}`;'));
  assert.ok(preview.includes('<span className="num">{displayText}</span>'));
  assert.ok(preview.includes("data-audio-meter={meter.percent}"));
  assert.ok(preview.includes("data-audio-meter-db={dbText}"));
  assert.ok(preview.includes('title={`${meter.percent}% · ${dbText}`}'));
  assert.ok(preview.includes("width: `${Math.min(92, Math.max(4, meter.gain * 46))}%`"));
  assert.ok(preview.includes("width: `${Math.min(92, Math.max(4, meter.gain * 43))}%`"));
  assert.ok(preview.includes('className="studio-meter-stereo"'));
  assert.ok(preview.includes("playing={playing}"));
  assert.ok(!preview.includes("const gain = audioGainAt(project, playhead, assets, assetPeaks);"));
});

test("E1: studio time rounding carries at the displayed precision", () => {
  // Truncating (sec % 1) * 100 rendered 3599.99 as "59:59.98" and 3599.999
  // as "59:59.99"; rounding at the shown precision must carry into the next
  // second/minute/hour without changing exact ticks.
  assert.equal(model.formatStudioTime(3599.99, "hundredths"), "59:59.99");
  assert.equal(model.formatStudioTime(3599.99, "hundredths", true), "59:59.99");
  assert.equal(model.formatStudioTime(3599.999, "hundredths"), "1:00:00.00");
  assert.equal(model.formatStudioTime(3599.999, "hundredths", true), "1:00:00.00");
  assert.equal(model.formatStudioTime(59.999, "hundredths"), "1:00.00");
  assert.equal(model.formatStudioTime(0.999, "tenths"), "0:01.0");
  assert.equal(model.formatStudioTime(0.29, "hundredths"), "0:00.29");
  assert.equal(model.formatStudioTime(3599.996, "none"), "1:00:00");
  assert.equal(model.formatStudioTime(3599.25, "hundredths"), "59:59.25");
  assert.equal(model.formatStudioTime(5.25, "hundredths", true), "00:05.25");
  assert.equal(model.formatStudioTime(3661.5, "hundredths", true), "1:01:01.50");
});

test("E3: emoji ZWJ, flags, skin tones and keycaps wrap as single clusters", () => {
  const family = "👨‍👩‍👧‍👦";
  const flag = "🇰🇷";
  const heart = "❤️";
  const thumb = "👍🏽";
  const keycap = "1️⃣";
  const technologist = "👩‍💻";

  // 12 families used to measure as 12×(4 emoji + 3 ZWJ) and split into 3
  // lines mid-sequence; each family now counts as one 1.2em cluster.
  assert.equal(model.wrapCaptionText(family.repeat(12), 42), family.repeat(12));
  const famLines = model.wrapCaptionText(family.repeat(40), 42).split("\n");
  assert.deepEqual(famLines.map((l) => [...l].length), [210, 70]);
  assert.equal(famLines.join(""), family.repeat(40), "no family sequence may be split");
  assert.ok(!famLines.some((l) => l.startsWith("\u200d") || l.endsWith("\u200d")));

  const flagLines = model.wrapCaptionText(flag.repeat(40), 42).split("\n");
  assert.deepEqual(flagLines.map((l) => [...l].length), [60, 20]);
  assert.equal(flagLines.join(""), flag.repeat(40));

  const heartLines = model.wrapCaptionText(heart.repeat(31), 42).split("\n");
  assert.deepEqual(heartLines.map((l) => [...l].length), [60, 2]);
  assert.equal(heartLines.join(""), heart.repeat(31));

  const thumbLines = model.wrapCaptionText(thumb.repeat(31), 42).split("\n");
  assert.deepEqual(thumbLines.map((l) => [...l].length), [60, 2]);
  assert.equal(thumbLines.join(""), thumb.repeat(31));

  const techLines = model.wrapCaptionText(technologist.repeat(31), 42).split("\n");
  assert.deepEqual(techLines.map((l) => [...l].length), [90, 3]);
  assert.equal(techLines.join(""), technologist.repeat(31));

  assert.equal(model.wrapCaptionText(keycap.repeat(5), 42), keycap.repeat(5));
  assert.equal(
    model.wrapCaptionText("가".repeat(80), 42),
    ["가".repeat(35), "가".repeat(35), "가".repeat(10)].join("\n"),
    "plain Korean wrapping is unchanged",
  );
  assert.ok(studioRs.includes("fn caption_cluster_end(chars: &[char], start: usize) -> usize"));
  assert.ok(studioRs.includes("fn caption_range_width_milli(chars: &[char]) -> i32"));
});

test("E3: quad/5.1/7.1 stereo downmix matches FFmpeg before the shared limiter", () => {
  const half = Math.SQRT1_2;
  const peakOf = (samples: number[]) => {
    const channels = samples.map((v) => new Float32Array([v]));
    return model.stereoDownmixPeak(channels);
  };
  // FFmpeg `aformat=channel_layouts=stereo` sums centre/back at -3 dB and drops LFE.
  assert.ok(Math.abs(peakOf([0.5, 0.5, 0.5, 0.5]) - 0.5 * (1 + half)) < 1e-6, "quad: FL + √½·BL");
  assert.ok(Math.abs(peakOf([0.5, 0.5, 0.5, 0.5, 0.5, 0.5]) - 0.5 * (1 + 2 * half)) < 1e-6, "5.1: FL + √½·(FC + BL)");
  assert.ok(Math.abs(peakOf([0, 0, 0, 0.9, 0, 0]) - 0) < 1e-9, "5.1 LFE must be dropped");
  assert.ok(
    Math.abs(peakOf([0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5]) - 0.5 * (1 + 3 * half)) < 1e-6,
    "7.1: FL + √½·(FC + BL + SL)",
  );
  // Stereo stays per-channel (anti-phase must not cancel); unsupported counts fall back.
  assert.ok(
    Math.abs(
      model.stereoDownmixPeak([new Float32Array([0.35, -0.35]), new Float32Array([-0.35, 0.35])]) - 0.35,
    ) < 1e-6,
    "stereo must keep the per-channel peak",
  );
  assert.equal(model.stereoDownmixTaps(2), null);
  assert.equal(model.stereoDownmixTaps(3), null);
  assert.equal(model.stereoDownmixTaps(5), null);
  assert.equal(model.stereoDownmixTaps(4)?.length, 4);
  assert.equal(model.stereoDownmixTaps(6)?.length, 5);
  assert.equal(model.stereoDownmixTaps(8)?.length, 7);

  // Normalize must target the post-downmix peak so 5.1/7.1 does not slam the limiter.
  const downmixed = peakOf([0.5, 0.5, 0.5, 0.5, 0.5, 0.5]);
  const gain = model.normalizeGainForPeak(downmixed);
  assert.ok(Math.abs(downmixed * gain - model.STUDIO_NORMALIZE_TARGET_PEAK) < 1e-6);

  // Rust and preview share the same supported layouts and peak filter.
  assert.ok(studioRs.includes("fn has_ffmpeg_stereo_downmix(channels: u32) -> bool {\n    matches!(channels, 4 | 6 | 8)"));
  assert.ok(studioRs.includes("fn audio_peak_filter(channels: u32) -> &'static str"));
  assert.ok(studioRs.includes("analyze_audio_peak(&ffmpeg, &source, probe.channels)"));
  assert.ok(studioRs.includes("pub channels: u32,"));
  assert.ok(studioRs.includes("channels: probe.channels,"));
  assert.ok(studioRs.includes("channels: probe.channels,\n        cached: false,"));
  assert.ok(preview.includes("const taps = stereoDownmixTaps(channels);"));
  assert.ok(preview.includes("setAssetChannels((prev) => ({ ...prev, ...nextChannels }))"));
  assert.ok(preview.includes("source.connect(splitter);"));
  assert.ok(preview.includes("merger.connect(node);"));
  assert.ok(preview.includes("data-audio-downmix={stereoDownmixTaps(channels) ? channels : 0}"));
  assert.ok(mediaTs.includes("async function browserMediaChannels("));
  assert.ok(mediaTs.includes("channels = await browserMediaChannels(url)"));
});

test("E3: silent clip-library source does not duck the preview mix after studio_peaks", () => {
  const project = model.createProjectFromClip({
    id: "silent-clip",
    path: "/media/silent-clip.mp4",
    durationSec: 2,
    sizeBytes: 1,
  });
  const source = project.assets[0];
  // Clip has no stream metadata, so the initial project deliberately assumes
  // audio until the native probe answers.
  assert.equal(source.hasAudio, true);

  const bedAsset: StudioAsset = {
    id: "asset-tone-bed",
    name: "tone-bed.wav",
    kind: "audio",
    path: "/media/tone-bed.wav",
    durationSec: 2,
    width: 0,
    height: 0,
    fps: 0,
    hasAudio: true,
    channels: 2,
    sizeBytes: 1,
  };
  let edited = { ...project, assets: [...project.assets, bedAsset] };
  const audioTrack = edited.tracks.find((track) => track.kind === "audio");
  assert.ok(audioTrack);
  let bed = model.mediaClipFromAsset(bedAsset, "audio", 0, "bed");
  bed = { ...bed, duration: 2, sourceSpan: 2, volume: 1, normalize: false, ducking: true };
  edited = model.addClip(edited, audioTrack.id, bed);
  edited = model.updateClip(edited, "bed", { ducking: true, normalize: false });

  const rawAssets = Object.fromEntries(edited.assets.map((asset) => [asset.id, asset])) as Record<string, StudioAsset>;
  const rawMix = model.audioMixAt(edited, 0.5, rawAssets);
  assert.equal(rawMix.find((item) => item.clip.id === "bed")?.gain, model.STUDIO_DUCKING_GAIN);
  assert.ok(rawMix.some((item) => item.clip.assetId === source.id));

  // Native `peaks_for()` returns `buckets: []` and `channels: 0` only when
  // ffprobe found no audio stream. Placeholder/legacy payloads stay unknown.
  assert.equal(model.audioProbeHasStream(null), null);
  assert.equal(model.audioProbeHasStream(undefined), null);
  assert.equal(model.audioProbeHasStream({ buckets: [], channels: 0 }), false);
  assert.equal(model.audioProbeHasStream({ buckets: [0.2], channels: 0 }), null);
  assert.equal(model.audioProbeHasStream({ buckets: [], channels: 2 }), true);
  assert.equal(model.audioProbeHasStream({ buckets: [0.2], channels: 2 }), true);

  const silent = { [source.id]: true };
  const effective = model.applySilentAssetAudio(rawAssets, silent);
  assert.equal(effective[source.id].hasAudio, false, "probe-confirmed silence removes the phantom voice");
  assert.equal(effective[source.id].channels, 0);
  assert.equal(effective[bedAsset.id].hasAudio, true, "other assets keep their declared audio");
  assert.equal(rawAssets[source.id].hasAudio, true, "the saved project asset is not mutated by the preview overlay");

  const effectiveMix = model.audioMixAt(edited, 0.5, effective);
  assert.equal(effectiveMix.find((item) => item.clip.id === "bed")?.gain, 1, "silent source must not duck the bed");
  assert.ok(!effectiveMix.some((item) => item.clip.assetId === source.id), "silent source is excluded like FFmpeg");

  // A real audio stream keeps the declared ducking behaviour.
  const audible = model.applySilentAssetAudio(rawAssets, {});
  assert.equal(model.audioMixAt(edited, 0.5, audible).find((item) => item.clip.id === "bed")?.gain, 0.28);

  // A project that only holds the silent source no longer triggers the audio
  // trim probe once studio_peaks has answered.
  const sourceOnly = Object.fromEntries(
    project.assets.map((asset) => [asset.id, asset]),
  ) as Record<string, StudioAsset>;
  assert.equal(model.projectHasAudio(project, sourceOnly), true);
  assert.equal(
    model.projectHasAudio(project, model.applySilentAssetAudio(sourceOnly, { [source.id]: true })),
    false,
  );

  // UI wiring: StudioPreview consumes the probe verdict for every audio path.
  assert.ok(preview.includes("const [silentAssets, setSilentAssets]"));
  assert.ok(preview.includes("applySilentAssetAudio(assets, silentAssets)"));
  assert.ok(preview.includes("projectHasAudio(project, effectiveAssets)"));
  assert.ok(preview.includes("if (audioProbeHasStream(result) === false)"));
  assert.ok(preview.includes("previewSilenceCache.add(asset.id)"));
  assert.ok(preview.includes("if (previewSilenceCache.has(asset.id))"));
  assert.ok(preview.includes("setSilentAssets((prev) => ({ ...prev, ...nextSilent }))"));
  assert.ok(preview.includes("assets={effectiveAssets}"));
  assert.ok(preview.includes("<AudioMeter project={project} assets={effectiveAssets}"));

  // Rust remains the probe source of truth: no audio stream returns empty
  // buckets and zero channels, which the exporter excludes from its mix.
  assert.ok(studioRs.includes("if !probe.has_audio {"));
  assert.ok(studioRs.includes("buckets: vec![],\n            peak: Some(0.0),\n            channels: probe.channels,"));
});

test("E3: changing clip speed remaps keyframes to the new clip timeline instead of flattening them", () => {
  const asset: StudioAsset = {
    id: "asset-speed-kf",
    name: "speed-kf.mp4",
    kind: "video",
    path: "/speed-kf.mp4",
    durationSec: 10,
    width: 640,
    height: 360,
    fps: 30,
    hasAudio: false,
    sizeBytes: 10,
  };
  let project = model.createBlankProject("speed-keyframes");
  project = model.addClip(
    project,
    project.tracks[0].id,
    model.mediaClipFromAsset(asset, "video", 0, "speed-kf"),
  );
  let clip = model.locateClip(project, "speed-kf")!.clip;
  clip.keyframes = [
    { ...model.makeKeyframe(0, { scale: 0.3 }), id: "k0", easing: "linear" },
    { ...model.makeKeyframe(5, { scale: 0.9 }), id: "k1", easing: "linear" },
    { ...model.makeKeyframe(10, { scale: 0.3 }), id: "k2", easing: "linear" },
  ];
  project = model.normalizeProject(project);

  // 1x -> 2x shortens the 10s source timeline to 5s. Keyframes must stay on
  // the same source moments (0/2.5/5s); the old code left 5s/10s in place,
  // normalizeProject() clamped 10s onto 5s, and dedupe kept the endpoint 0.3
  // over the interior peak 0.9, flattening the animation to a constant 0.3.
  const fast = model.changeClipSpeed(project, "speed-kf", 2);
  clip = model.locateClip(fast, "speed-kf")!.clip;
  assert.equal(clip.duration, 5);
  assert.deepEqual(
    clip.keyframes.map((keyframe) => [keyframe.id, keyframe.at, keyframe.scale, keyframe.easing]),
    [
      ["k0", 0, 0.3, "linear"],
      ["k1", 2.5, 0.9, "linear"],
      ["k2", 5, 0.3, "linear"],
    ],
  );
  assert.deepEqual(
    [0, 1.25, 2.5, 3.75, 5].map((time) => Number(model.transformAt(clip, time).scale.toFixed(6))),
    [0.3, 0.6, 0.9, 0.6, 0.3],
  );

  // 2x -> 0.5x stretches the source timeline to 20s. Using the prior
  // remapped curve, the same source anchors land at 0/10/20s instead of
  // ending the animation at 5s and holding the last value for 15s.
  const slow = model.changeClipSpeed(fast, "speed-kf", 0.5);
  clip = model.locateClip(slow, "speed-kf")!.clip;
  assert.equal(clip.duration, 20);
  assert.deepEqual(
    clip.keyframes.map((keyframe) => [keyframe.id, keyframe.at, keyframe.scale]),
    [
      ["k0", 0, 0.3],
      ["k1", 10, 0.9],
      ["k2", 20, 0.3],
    ],
  );
  assert.deepEqual(
    [0, 5, 10, 15, 20].map((time) => Number(model.transformAt(clip, time).scale.toFixed(6))),
    [0.3, 0.6, 0.9, 0.6, 0.3],
  );

  // A freeze hold is real-time still footage, so source keyframes scale with
  // sourceSpan/speed while keyframes inside the hold keep their offset from
  // the source end (and the clip still ends at 5s + 2s = 7s).
  let frozen = model.cloneProject(project);
  frozen = model.setClipFreeze(frozen, "speed-kf", 2);
  clip = model.locateClip(frozen, "speed-kf")!.clip;
  clip.keyframes = [
    { ...model.makeKeyframe(0, { scale: 0.3 }), id: "k0", easing: "linear" },
    { ...model.makeKeyframe(5, { scale: 0.9 }), id: "k1", easing: "linear" },
    { ...model.makeKeyframe(10, { scale: 0.3 }), id: "k2", easing: "linear" },
    { ...model.makeKeyframe(12, { scale: 0.1 }), id: "k3", easing: "linear" },
  ];
  frozen = model.normalizeProject(frozen);
  const frozenFast = model.changeClipSpeed(frozen, "speed-kf", 2);
  clip = model.locateClip(frozenFast, "speed-kf")!.clip;
  assert.equal(clip.duration, 7);
  assert.deepEqual(
    clip.keyframes.map((keyframe) => [keyframe.at, keyframe.scale]),
    [
      [0, 0.3],
      [2.5, 0.9],
      [5, 0.3],
      [7, 0.1],
    ],
  );
});

test("E3: positive sub-2ms audio fades and auto-crossfades have no export dead zone", () => {
  for (const duration of [1 / 96000, 1 / 48000, 0.001, 0.002, 0.05]) {
    const clip = {
      ...model.blankClip({ id: "faded", start: 0.25, duration: 1 }),
      kind: "audio" as const, sourceSpan: 1, volume: 1,
      fadeIn: duration, fadeOut: duration,
    };
    assert.equal(model.clipAudioGain(clip, 0, false), 0);
    assert.ok(Math.abs(model.clipAudioGain(clip, duration / 2, false) - 0.5) < 1e-9);
    assert.equal(model.clipAudioGain(clip, 0.5, false), 1);
    assert.ok(Math.abs(model.clipAudioGain(clip, 1 - duration / 2, false) - 0.5) < 1e-9);
    assert.equal(model.clipAudioGain(clip, 1, false), 0);
  }
  const zero = { ...model.blankClip({ id: "zero", duration: 1 }), volume: 1 };
  assert.equal(model.clipAudioGain(zero, 0, false), 1, "zero remains a hard edge");
  let project = model.createBlankProject("tiny-audio-overlap");
  project.autoCrossfade = true;
  const track = project.tracks.find((t) => t.kind === "audio")!;
  for (const [id, start] of [["a", 0.25], ["b", 1.249]] as const) {
    project = model.addClip(project, track.id, {
      ...model.blankClip({ id, start, duration: 1 }), kind: "audio", sourceSpan: 1, volume: 1,
    });
  }
  const mix = model.audioMixAt(project, 1.2495);
  assert.equal(mix.length, 2);
  for (const { gain } of mix) assert.ok(Math.abs(gain - 0.5) < 1e-9);
  assert.ok(Math.abs(mix.reduce((sum, item) => sum + item.gain, 0) - 1) < 1e-9);
  const start = studioRs.indexOf("fn build_audio_node(");
  const end = studioRs.indexOf("fn overlay_layer(", start);
  const chain = studioRs.slice(start, end);
  assert.ok(!chain.includes("fade_in > 0.002") && !chain.includes("fade_out > 0.002"),
    "export must not drop positive fades at or below 2ms");
  assert.ok(chain.includes("if fade_in > 0.0") && chain.includes("if fade_out > 0.0"));
  assert.ok(chain.includes("afade=t=in:ss=0:ns={}"));
  assert.ok(chain.includes("afade=t=out:ss={}:ns={}"));
  assert.ok(chain.indexOf("aresample=48000,aformat=") < chain.indexOf("afade=t=in"),
    "sample-count fades must follow conversion to the fixed 48kHz mix rate");
});

test("E3: positive sub-2ms visual fades preserve first-frame opacity and short overlaps", () => {
  for (const duration of [1e-9, 0.00001, 0.001, 0.002, 0.05]) {
    const clip = { ...model.blankClip({ id: "short-visual", start: 0.2, duration: 0.301 }),
      fadeIn: duration, fadeOut: duration };
    assert.equal(model.transformAt(clip, 0).opacity, 0);
    assert.ok(Math.abs(model.transformAt(clip, duration / 2).opacity - 0.5) < 1e-9);
    assert.equal(model.transformAt(clip, 0.1).opacity, 1);
  }
  const outgoing = { ...model.blankClip({ id: "a", start: 0.2, duration: 0.301 }), crossfade: 0.001 };
  const incoming = model.blankClip({ id: "b", start: 0.5, duration: 0.3 });
  assert.equal(model.transformAt(incoming, 0, [outgoing, incoming]).opacity, 0);
  assert.ok(Math.abs(model.transformAt(incoming, 0.0005, [outgoing, incoming]).opacity - 0.5) < 1e-9);
  const clip = { ...outgoing, crossfade: 0, fadeOut: 0.002 };
  assert.ok(Math.abs(model.transformAt(clip, 0.3).opacity - 0.5) < 1e-9);
  const start = studioRs.indexOf("fn fade_suffix(");
  const suffix = studioRs.slice(start, studioRs.indexOf("fn build_audio_node(", start));
  assert.ok(!suffix.includes("fade_in > 0.002") && !suffix.includes("fade_out > 0.002"),
    "a positive visual fade must not become an opaque first frame or a hard overlap cut");
  assert.ok(suffix.includes("if fade_in > 0.0") && suffix.includes("if fade_out > 0.0"));
  assert.match(suffix, /sendcmd=f=/, "even sub-microsecond fades must sample their first-frame alpha");
});

test("E3: 50ms visual fades sample continuous alpha at each actual output frame", () => {
  const clip = { ...model.blankClip({ id: "fractional-frame-fade", start: 0.2, duration: 0.4 }),
    fadeIn: 0.05, fadeOut: 0.05 };
  assert.ok(Math.abs(model.transformAt(clip, 1 / 30).opacity - 2 / 3) < 1e-9);
  assert.ok(Math.abs(model.transformAt(clip, 11 / 30).opacity - 2 / 3) < 1e-9);
  const start = studioRs.indexOf("fn fade_suffix(");
  const suffix = studioRs.slice(start, studioRs.indexOf("fn build_audio_node(", start));
  assert.ok(!suffix.includes("fade=t=in:") && !suffix.includes("fade=t=out:"),
    "FFmpeg fade rounds 50ms to frame counts instead of sampling the preview envelope");
  assert.match(suffix, /sendcmd=f=/);
  assert.match(suffix, /colorchannelmixer@/);
});

test("E3: short retimed source EOF stays visible throughout a tail freeze", () => {
  const clip = { ...model.blankClip({ id: "eof", start: 0.2, duration: 0.4125 }),
    sourceSpan: 0.05, speed: 4, freeze: 0.4 };
  for (const local of [0, 1 / 30, 0.2, 0.4]) {
    assert.ok(Math.abs(model.previewSourceTarget(clip, local) - Math.min(local * 4, 0.0499)) < 1e-9);
    assert.equal(model.transformAt(clip, local).opacity, 1);
  }
  const start = studioRs.indexOf("fn build_media_layer(");
  const end = studioRs.indexOf("let base_label", start);
  const video = studioRs.slice(studioRs.indexOf("let source_span = timing.source_span", start), end);
  assert.match(video, /tpad=stop_mode=clone:stop_duration=\{source_pad:\.4\},setpts=\(PTS-STARTPTS\)\/\{speed:\.4\},fps=/,
    "retain the decoded source frame before fps EOF rounding can erase the stream; trim bounds the safety pad");
});


test("R13: current editor caps an extended clip at playable source plus 10 s freeze", () => {
  const asset: StudioAsset = {
    id: "a-r13-extend",
    name: "replay-cam.mp4",
    kind: "video",
    path: "/replay-cam.mp4",
    durationSec: 2,
    width: 1920,
    height: 1080,
    fps: 30,
    hasAudio: false,
    sizeBytes: 12,
  };
  let project = model.createBlankProject("r13-extend");
  project = model.addClip(
    project,
    project.tracks[0].id,
    model.mediaClipFromAsset(asset, "video", 0, "r13-clip"),
  );
  // The newer Studio span invariant caps fresh edits at source + MAX_FREEZE.
  // R13's native tests separately keep legacy/raw export requests visible all
  // the way to their explicit out-point, even beyond this editor limit.
  project = model.updateClip(project, "r13-clip", { duration: 15 });
  const clip = model.locateClip(project, "r13-clip")!.clip;
  assert.equal(clip.duration, 12);
  assert.equal(clip.sourceSpan, 2);
  assert.equal(clip.freeze, 10);
  assert.equal(model.projectDuration(project), 12);
  assert.ok(
    model.visiblePreviewClipsAt(project, 11.5, { [asset.id]: asset }).some(
      (item) => item.clip.id === "r13-clip",
    ),
    "preview keeps the final source frame mounted through the capped freeze",
  );
  assert.equal(model.transformAt(clip, 11.5, []).opacity, 1);
});

test("R14: auto crossfade caps long overlaps at 2 s like the Rust normalizer", () => {
  let project = model.createBlankProject("r14-crossfade");
  const trackId = project.tracks[0].id;
  project = model.addClip(project, trackId, model.blankClip({ id: "r14-red", start: 0, duration: 6 }));
  project = model.addClip(project, trackId, model.blankClip({ id: "r14-blue", start: 2, duration: 6 }));
  const track = project.tracks[0];
  assert.equal(track.clips.length, 2);
  // 4 s of overlap: preview normalization caps the auto crossfade at 2 s.
  assert.equal(track.clips[0].crossfade, 2);
  assert.equal(track.clips[1].crossfade, 0);
  // Preview alpha at t=3 s: first shot fully opaque, second at 50%.
  assert.equal(model.transitionAlpha(track.clips[0], track.clips, 3), 1);
  assert.ok(Math.abs(model.transitionAlpha(track.clips[1], track.clips, 1) - 0.5) < 1e-9);
  // Preview alpha at t=5 s: first shot half faded, second fully opaque.
  assert.ok(Math.abs(model.transitionAlpha(track.clips[0], track.clips, 5) - 0.5) < 1e-9);
  assert.equal(model.transitionAlpha(track.clips[1], track.clips, 3), 1);
  // Rust normalize_project recomputes the same field for the export request;
  // it must use the identical 2 s ceiling and reset the trailing clip.
  assert.ok(studioRs.includes("const MAX_AUTO_CROSSFADE: f64 = 2.0;"));
  assert.ok(studioRs.includes(".min(MAX_AUTO_CROSSFADE)"));
  assert.ok(studioRs.includes("clip.crossfade = 0.0;"));
});

function r15PreviewProject(aspect: "16:9" | "9:16", backgroundBlur: boolean) {
  const asset: StudioAsset = {
    id: "asset-r15-preview",
    name: "r15-red.mp4",
    kind: "video",
    path: "/mock/r15-red.mp4",
    durationSec: 2,
    width: 640,
    height: 360,
    fps: 30,
    hasAudio: false,
    sizeBytes: 1024,
  };
  let project = model.createBlankProject(`r15-preview-${aspect}`);
  project.aspect = aspect;
  project.width = aspect === "9:16" ? 360 : 640;
  project.height = aspect === "9:16" ? 640 : 360;
  project.assets = [asset];
  const track = project.tracks.find((candidate) => candidate.kind === "video")!;
  const clip = model.mediaClipFromAsset(asset, "video", 0, "r15-preview-clip");
  clip.duration = 2;
  clip.sourceSpan = 2;
  clip.scale = 0.5;
  clip.backgroundBlur = backgroundBlur;
  project = model.addClip(project, track.id, clip);
  return { project: model.normalizeProject(project), asset };
}

test("R15: wide Studio preview mounts the background blur layer that export renders", async () => {
  // Render the real StudioPreview component (not a source-string proxy). The
  // 16:9 UI exposes the per-clip background blur toggle and Rust export honors
  // it at every aspect; the preview must therefore mount the same bg layer.
  const { createServer } = await import("vite");
  const React = await import("react");
  const { renderToStaticMarkup } = await import("react-dom/server");
  const { mkdirSync, writeFileSync } = await import("node:fs");
  const { join } = await import("node:path");
  const server = await createServer({
    root: new URL("../", import.meta.url).pathname,
    appType: "custom",
    logLevel: "error",
    server: { middlewareMode: true, hmr: false, watch: null },
  });
  try {
    const { StudioPreview } = await server.ssrLoadModule("/src/screens/StudioPreview.tsx");
    const render = (aspect: "16:9" | "9:16", backgroundBlur: boolean) => {
      const { project, asset } = r15PreviewProject(aspect, backgroundBlur);
      const html = renderToStaticMarkup(
        React.createElement(StudioPreview, {
          project,
          assets: { [asset.id]: asset },
          assetUrls: { [asset.id]: "blob:r15-red" },
          playheadClock: createPlayheadClock(0),
          playing: false,
          shuttleRate: 0,
          previewScale: 1,
          proxyLabel: "none",
          onSeek: () => {},
          onTogglePlay: () => {},
          onStop: () => {},
          onShuttle: () => {},
          onStep: () => {},
          onSplit: () => {},
          onToggleSnap: () => {},
          onToggleCrossfade: () => {},
          onAddCaption: () => {},
          onAddSticker: () => {},
        }),
      );
      return { project, html };
    };

    const wideBlur = render("16:9", true);
    const wideControl = render("16:9", false);
    const tallBlur = render("9:16", true);
    const observed = {
      test: "R15 preview/export background blur parity",
      projectAspect: wideBlur.project.aspect,
      clipBackgroundBlur: true,
      wideBlurLayerBgPresent: wideBlur.html.includes('class="studio-layer-bg"'),
      wideControlLayerBgPresent: wideControl.html.includes('class="studio-layer-bg"'),
      tallBlurLayerBgPresent: tallBlur.html.includes('class="studio-layer-bg"'),
      wideStageIsShorts: wideBlur.html.includes("studio-stage-scroll is-shorts"),
      tallStageIsShorts: tallBlur.html.includes("studio-stage-scroll is-shorts"),
      wideBgBeforeForeground:
        wideBlur.html.indexOf('class="studio-layer-bg"') >= 0 &&
        wideBlur.html.indexOf('class="studio-layer-bg"') <
          wideBlur.html.indexOf('class="studio-preview-layer'),
    };
    const evidenceDir = process.env.FULLMOON_R15_EVIDENCE;
    if (evidenceDir) {
      mkdirSync(evidenceDir, { recursive: true });
      writeFileSync(join(evidenceDir, "r15-preview-16x9.html"), wideBlur.html);
      writeFileSync(join(evidenceDir, "r15-preview-observed.json"), JSON.stringify(observed, null, 2));
    }

    assert.equal(observed.wideStageIsShorts, false, "primary reproduction must remain a 16:9 project");
    assert.equal(
      observed.wideBlurLayerBgPresent,
      true,
      "16:9 preview must mount the blurred background layer when backgroundBlur is enabled, matching Rust export",
    );
    assert.equal(observed.wideControlLayerBgPresent, false, "backgroundBlur=false must not mount a bg layer");
    assert.equal(observed.tallStageIsShorts, true, "9:16 stage styling must remain intact");
    assert.equal(observed.tallBlurLayerBgPresent, true, "9:16 background blur must remain intact");
    assert.equal(observed.wideBgBeforeForeground, true, "bg layer must paint directly below its foreground");
  } finally {
    await server.close();
  }
});
