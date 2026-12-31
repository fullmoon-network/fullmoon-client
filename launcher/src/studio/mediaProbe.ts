/* DOM-only probe for browser media imports, kept separate from the editor
 * model so it can be unit-tested without the Tauri/MockCore module graph. */
type AudibleMediaElement = HTMLMediaElement & {
  mozHasAudio?: boolean;
  audioTracks?: { length: number } | null;
  captureStream?: () => MediaStream;
};

/** Browser builds cannot run ffprobe. Chromium exposes embedded audio tracks
 * through captureStream(), Firefox through mozHasAudio, and Safari through
 * audioTracks; keep audio when the host exposes none of those probes. */
export function mediaElementHasAudio(el: HTMLMediaElement): boolean {
  const probe = el as AudibleMediaElement;
  if (typeof probe.mozHasAudio === "boolean") return probe.mozHasAudio;
  if (probe.audioTracks && typeof probe.audioTracks.length === "number") {
    return probe.audioTracks.length > 0;
  }
  if (typeof probe.captureStream === "function") {
    try {
      const stream = probe.captureStream();
      const hasAudio = stream.getAudioTracks().length > 0;
      for (const track of stream.getTracks()) track.stop();
      return hasAudio;
    } catch {
      /* captureStream is unavailable for this file/element */
    }
  }
  return true;
}

/** WebKitGTK (the Tauri Linux webview) reports a bogus HTMLMediaElement
 * currentTime — it jumps about 1.3 s ahead and then stalls — as soon as the
 * element is attached to a MediaElementAudioSourceNode, which collapses the
 * paired-audio preview clock. Keep those builds on the native element volume
 * path (gain clamped to 1) and only take the WebAudio gain graph where the
 * media clock stays intact. */
export function webAudioRouteKeepsMediaClock(userAgent?: string): boolean {
  const ua = userAgent ?? (typeof navigator !== "undefined" ? navigator.userAgent : "");
  if (!ua) return true;
  const appleWebKit = /AppleWebKit\//.test(ua);
  const chromium = /Chrome\/|Chromium\/|HeadlessChrome\//.test(ua);
  const linux = /Linux/.test(ua);
  return !(appleWebKit && linux && !chromium);
}
