import { PREVIEW_MAX_MEDIA_RATE } from "./model.ts";

/* Preview media sync policy, kept pure so contract tests can exercise the
 * timeline-jump and seek decisions without a browser. The preview transport
 * runs freely while a media element seeks; the thresholds below are sized to
 * absorb that seek latency instead of re-issuing a seek every animation frame. */
export const PREVIEW_VIDEO_AUDIO_SEEK_TOLERANCE = 0.12;
export const PREVIEW_VIDEO_AUDIO_RATE_GAIN = 12;
export const PREVIEW_VIDEO_AUDIO_RATE_LIMIT = 1;
export const PREVIEW_VIDEO_AUDIO_SEEK_COOLDOWN_MS = 350;
export const PREVIEW_VIDEO_SILENT_SYNC_TOLERANCE = 0.18;
export const PREVIEW_PAUSED_SYNC_TOLERANCE = 0.002;
export const PREVIEW_AUDIO_SYNC_DEADBAND = 0.08;
export const PREVIEW_AUDIO_SEEK_TOLERANCE = 0.75;
export const PREVIEW_TIMELINE_JUMP_TOLERANCE = 0.12;
export const PREVIEW_TIMELINE_JUMP_RATE_SLACK = 0.05;

export interface PreviewTargetSample {
  target: number;
  at: number;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/** A ruler click or scrub moves source time far beyond wall-clock playback.
 * signedMediaRate is negative during reverse shuttle, so normal reverse
 * movement is not mistaken for a jump on every animation frame. */
export function isPreviewTimelineJump(
  prev: PreviewTargetSample | null,
  target: number,
  now: number,
  signedMediaRate: number,
): boolean {
  if (!prev) return false;
  /* Match the transport loop's 0.1 s dt cap so a dropped frame is not
   * mistaken for a timeline jump during 2x/4x shuttle playback. */
  const elapsed = Math.min(0.1, Math.max(0, (now - prev.at) / 1000));
  const expected = signedMediaRate * elapsed;
  const delta = target - prev.target;
  /* At 16x a single animation frame advances source time by ~0.27 s, and
   * onSeeked/onLoadedMetadata resyncs land a few ms after a transport tick.
   * A fixed 0.12 s window therefore reports ordinary playback as a jump and
   * forces a seek on every resync, so the threshold carries one frame of
   * rate-scaled slack (0.05 s of wall time at the current media rate). */
  const tolerance = Math.max(
    PREVIEW_TIMELINE_JUMP_TOLERANCE,
    Math.abs(signedMediaRate) * PREVIEW_TIMELINE_JUMP_RATE_SLACK,
  );
  return Math.abs(delta) > tolerance && Math.abs(delta - expected) > tolerance;
}

function previewAudioSeekTolerance(mediaRate: number): number {
  /* A seek takes roughly the same wall time at every shuttle rate, so the
   * source-time lag it creates grows with mediaRate. */
  return Math.min(4, Math.max(PREVIEW_AUDIO_SEEK_TOLERANCE, mediaRate * 0.25));
}

function previewAudioClockTolerance(mediaRate: number): number {
  return Math.min(4, Math.max(1, mediaRate * 0.25));
}

function previewVideoSilentTolerance(mediaRate: number): number {
  return Math.max(PREVIEW_VIDEO_SILENT_SYNC_TOLERANCE, mediaRate * 0.15);
}

export interface PreviewAudioSyncInput {
  target: number;
  currentTime: number;
  mediaRate: number;
  shouldPlay: boolean;
  /** Transport is moving backwards and the browser element is seek-driven. */
  reverse: boolean;
  seeking: boolean;
  timelineJump: boolean;
}

export interface PreviewAudioSyncDecision {
  seek: boolean;
  playbackRate: number;
}

export function previewAudioSyncDecision(input: PreviewAudioSyncInput): PreviewAudioSyncDecision {
  const tolerance = input.shouldPlay
    ? previewAudioSeekTolerance(input.mediaRate)
    : PREVIEW_PAUSED_SYNC_TOLERANCE;
  const drift = input.target - input.currentTime;
  /* A new timeline jump must override an in-flight seek, but ordinary target
   * advancement while seeking is not a reason to restart that seek. Reverse
   * shuttle is seek-driven, so restarting every frame would prevent any frame
   * from being presented. A truly paused frame step still overrides so the
   * latest requested frame wins. */
  const seek =
    (input.timelineJump || Math.abs(drift) > tolerance) &&
    (input.timelineJump || !input.seeking || (!input.reverse && !input.shouldPlay));
  if (!input.shouldPlay) {
    return { seek, playbackRate: input.mediaRate };
  }
  const nudge =
    !seek && !input.seeking && Math.abs(drift) > PREVIEW_AUDIO_SYNC_DEADBAND
      ? clamp(
          drift * PREVIEW_VIDEO_AUDIO_RATE_GAIN,
          -PREVIEW_VIDEO_AUDIO_RATE_LIMIT,
          PREVIEW_VIDEO_AUDIO_RATE_LIMIT,
        )
      : 0;
  return {
    seek,
    playbackRate: clamp(input.mediaRate + nudge, 0.25, PREVIEW_MAX_MEDIA_RATE),
  };
}

export interface PreviewVideoSyncInput {
  target: number;
  audioTime: number | null;
  audioSeeking: boolean;
  currentTime: number;
  seeking: boolean;
  mediaRate: number;
  shouldPlay: boolean;
  /** Transport is moving backwards and the browser element is seek-driven. */
  reverse: boolean;
  timelineJump: boolean;
  msSinceLastSeek: number;
}

export interface PreviewVideoSyncDecision {
  seek: boolean;
  syncTarget: number;
  useAudioClock: boolean;
  playbackRate: number;
}

export function previewVideoSyncDecision(input: PreviewVideoSyncInput): PreviewVideoSyncDecision {
  /* A seeking <audio> reports the requested target immediately, before data
   * at that position exists. Never treat that as a playback clock. */
  const audioTime = input.audioTime;
  const useAudioClock =
    !input.timelineJump &&
    !input.reverse &&
    !input.audioSeeking &&
    audioTime !== null &&
    Math.abs(audioTime - input.target) <= previewAudioClockTolerance(input.mediaRate);
  const syncTarget = useAudioClock && audioTime !== null ? audioTime : input.target;
  const tolerance = input.shouldPlay
    ? useAudioClock
      ? PREVIEW_VIDEO_AUDIO_SEEK_TOLERANCE
      : previewVideoSilentTolerance(input.mediaRate)
    : PREVIEW_PAUSED_SYNC_TOLERANCE;
  const drift = syncTarget - input.currentTime;
  /* While the audio clock is valid, rate-nudge toward it instead of seeking
   * after a cooldown: seeking a video that is already chasing a moving audio
   * clock freezes currentTime and widens the A/V gap. The cooldown only
   * throttles fallback seeks when the audio clock is unavailable or seeking. */
  const canSeek =
    input.timelineJump ||
    Math.abs(drift) > 1 ||
    (!useAudioClock && !input.audioSeeking) ||
    (!useAudioClock && input.msSinceLastSeek > PREVIEW_VIDEO_AUDIO_SEEK_COOLDOWN_MS);
  const seek =
    Math.abs(drift) > tolerance &&
    canSeek &&
    (input.timelineJump || !input.seeking || (!input.reverse && !input.shouldPlay));
  const nudge =
    input.shouldPlay && useAudioClock && !seek && !input.seeking
      ? clamp(
          drift * PREVIEW_VIDEO_AUDIO_RATE_GAIN,
          -PREVIEW_VIDEO_AUDIO_RATE_LIMIT,
          PREVIEW_VIDEO_AUDIO_RATE_LIMIT,
        )
      : 0;
  return {
    seek,
    syncTarget,
    useAudioClock,
    playbackRate: input.shouldPlay
      ? clamp(input.mediaRate + nudge, 0.25, PREVIEW_MAX_MEDIA_RATE)
      : input.mediaRate,
  };
}
