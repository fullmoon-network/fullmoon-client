import assert from "node:assert/strict";
import test from "node:test";
import { filterClips, eventKinds } from "../src/core/clipLibrary.ts";
import type { Clip } from "../src/core/bindings.ts";
const clip = (id: string, extra: Partial<Clip> = {}): Clip => ({ id, path: `${id}.mp4`, thumbnailPath: null, createdAt: "2027-01-02T00:00:00Z", durationSec: 20, sizeBytes: 10, ...extra });
const clips = [clip("manual"), clip("event", { events: [{ kind: "kill", offsetS: 2 }] }), clip("excerpt", { sourceClipId: "event", events: [{ kind: "death", offsetS: 8 }] }), clip("locked", { pinned: true }), clip("locked-event", { pinned: true, events: [{ kind: "kill", offsetS: 1 }] })];
const ids = (list: Clip[]) => list.map((clip) => clip.id);
test("gallery tabs preserve order and archive overlaps manual/event clips", () => {
  assert.deepEqual(ids(filterClips(clips, "all", "")), ids(clips));
  assert.deepEqual(ids(filterClips(clips, "events", "")), ["event", "excerpt", "locked-event"]);
  assert.deepEqual(ids(filterClips(clips, "manual", "")), ["manual", "locked"]);
  assert.deepEqual(ids(filterClips(clips, "archive", "")), ["locked", "locked-event"]);
});
test("event kind filtering intersects every tab, including empty states", () => {
  assert.deepEqual(eventKinds(clips), ["death", "kill"]);
  assert.deepEqual(ids(filterClips(clips, "all", "kill")), ["event", "locked-event"]);
  assert.deepEqual(ids(filterClips(clips, "archive", "kill")), ["locked-event"]);
  assert.deepEqual(filterClips(clips, "manual", "kill"), []);
  assert.deepEqual(filterClips(clips, "events", "unknown"), []);
  assert.deepEqual(filterClips([], "all", ""), []);
});
