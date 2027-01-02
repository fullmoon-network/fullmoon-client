import type { Clip } from "./bindings";
export type ClipTab = "all" | "events" | "manual" | "archive";
export function filterClips(clips: Clip[], tab: ClipTab, kind: string): Clip[] {
  return clips.filter((clip) => {
    const event = Boolean(clip.sourceClipId || clip.events?.length);
    return (tab === "all" || (tab === "archive" ? clip.pinned : tab === "events" ? event : !event))
      && (!kind || Boolean(clip.events?.some((event) => event.kind === kind)));
  });
}
export function eventKinds(clips: Clip[]): string[] {
  return [...new Set(clips.flatMap((clip) => clip.events?.map((event) => event.kind) ?? []))].sort();
}
