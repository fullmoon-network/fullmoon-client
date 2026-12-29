import type { StudioAsset } from "./types";

export interface BuiltinAudioSpec {
  id: string;
  category: "bgm" | "sfx";
  titleKey: string;
  metaKey: string;
  durationSec: number;
  bpm?: number;
}

export const BUILTIN_AUDIO_ITEMS: BuiltinAudioSpec[] = [
  { id: "bgm-lofi", category: "bgm", titleKey: "studio.lib.bgmLofi", metaKey: "studio.lib.bgmLofiMeta", durationSec: 8.0, bpm: 84 },
  { id: "bgm-gaming", category: "bgm", titleKey: "studio.lib.bgmGaming", metaKey: "studio.lib.bgmGamingMeta", durationSec: 8.0, bpm: 128 },
  { id: "bgm-cinematic", category: "bgm", titleKey: "studio.lib.bgmCinematic", metaKey: "studio.lib.bgmCinematicMeta", durationSec: 8.0, bpm: 72 },
  { id: "sfx-kill", category: "sfx", titleKey: "studio.lib.sfxKill", metaKey: "studio.lib.sfxKillMeta", durationSec: 0.7 },
  { id: "sfx-whoosh", category: "sfx", titleKey: "studio.lib.sfxWhoosh", metaKey: "studio.lib.sfxWhooshMeta", durationSec: 0.65 },
  { id: "sfx-pop", category: "sfx", titleKey: "studio.lib.sfxPop", metaKey: "studio.lib.sfxPopMeta", durationSec: 0.28 },
  { id: "sfx-impact", category: "sfx", titleKey: "studio.lib.sfxImpact", metaKey: "studio.lib.sfxImpactMeta", durationSec: 1.1 },
];

const SAMPLE_RATE = 22050;
const urlCache = new Map<string, { url: string; sizeBytes: number }>();
let activeAudio: HTMLAudioElement | null = null;
let activeId: string | null = null;

function writeStr(view: DataView, offset: number, str: string) {
  for (let i = 0; i < str.length; i += 1) view.setUint8(offset + i, str.charCodeAt(i));
}

function synthSample(id: string, t: number, dur: number, idx: number): number {
  const envOut = Math.min(1, Math.max(0, (dur - t) / Math.min(0.15, dur * 0.25)));
  const envIn = Math.min(1, t / 0.015);
  const env = envIn * envOut;

  if (id === "bgm-lofi") {
    const chords = [
      [220, 261.63, 329.63, 392.0],
      [174.61, 220, 261.63, 329.63],
      [196.0, 246.94, 293.66, 349.23],
      [164.81, 196.0, 246.94, 293.66],
    ];
    const bar = Math.floor((t / dur) * 4) % 4;
    const beat = (t * (84 / 60)) % 1;
    let pad = 0;
    for (const f of chords[bar]) pad += Math.sin(2 * Math.PI * f * t) * 0.14;
    const kick = beat < 0.14 ? Math.sin(2 * Math.PI * (95 - beat * 420) * beat) * Math.exp(-beat * 26) * 0.32 : 0;
    const hat = Math.abs(beat - 0.5) < 0.03 ? ((Math.sin(idx * 12.9898) * 43758.5453) % 1) * 0.06 : 0;
    return (pad * (0.75 + 0.25 * Math.sin(2 * Math.PI * 1.4 * t)) + kick + hat) * env;
  }

  if (id === "bgm-gaming") {
    const arp = [261.63, 329.63, 392.0, 523.25, 392.0, 329.63, 293.66, 349.23];
    const step = Math.floor(t * (128 / 60) * 2);
    const local = (t * (128 / 60) * 2) % 1;
    const f = arp[step % arp.length];
    const lead = (Math.sin(2 * Math.PI * f * t) + 0.35 * Math.sin(4 * Math.PI * f * t)) * Math.exp(-local * 5.5) * 0.26;
    const bassF = step % 16 < 8 ? 65.41 : 73.42;
    const bass = Math.sin(2 * Math.PI * bassF * t) * 0.24;
    const beat = (t * (128 / 60)) % 1;
    const kick = beat < 0.12 ? Math.sin(2 * Math.PI * (120 - beat * 550) * beat) * Math.exp(-beat * 30) * 0.35 : 0;
    return (lead + bass + kick) * env;
  }

  if (id === "bgm-cinematic") {
    const f1 = t < dur / 2 ? 110 : 98;
    const f2 = f1 * 1.5;
    const f3 = f1 * 2.0;
    const swell = 0.55 + 0.45 * Math.sin(Math.PI * (t / dur));
    const pad =
      Math.sin(2 * Math.PI * f1 * t) * 0.24 +
      Math.sin(2 * Math.PI * f2 * t) * 0.16 +
      Math.sin(2 * Math.PI * f3 * t + Math.sin(t * 2.1) * 0.4) * 0.1;
    return pad * swell * env;
  }

  if (id === "sfx-kill") {
    const a = Math.sin(2 * Math.PI * 880 * t) * Math.exp(-t * 9.5) * 0.42;
    const b = t > 0.09 ? Math.sin(2 * Math.PI * 1318.5 * (t - 0.09)) * Math.exp(-(t - 0.09) * 7.5) * 0.42 : 0;
    return (a + b) * env;
  }

  if (id === "sfx-whoosh") {
    const p = t / dur;
    const bell = Math.sin(Math.PI * p);
    const noise = Math.sin(idx * 78.233 + t * 900) * Math.cos(idx * 19.19);
    const sweep = Math.sin(2 * Math.PI * (180 + 520 * bell) * t) * 0.22;
    return (noise * 0.28 + sweep) * bell * env;
  }

  if (id === "sfx-pop") {
    const freq = 520 * Math.exp(-t * 14) + 140;
    return Math.sin(2 * Math.PI * freq * t) * Math.exp(-t * 18) * 0.65 * env;
  }

  const sub = Math.sin(2 * Math.PI * (92 * Math.exp(-t * 3.5) + 36) * t) * Math.exp(-t * 3.2) * 0.65;
  const hit = t < 0.08 ? Math.sin(idx * 45.12) * Math.exp(-t * 35) * 0.35 : 0;
  return (sub + hit) * env;
}

export function getBuiltinAudioUrl(id: string): { url: string; sizeBytes: number } {
  const cached = urlCache.get(id);
  if (cached) return cached;
  const spec = BUILTIN_AUDIO_ITEMS.find((i) => i.id === id) ?? BUILTIN_AUDIO_ITEMS[0];
  const samples = Math.max(1, Math.floor(spec.durationSec * SAMPLE_RATE));
  const buffer = new ArrayBuffer(44 + samples * 2);
  const view = new DataView(buffer);
  writeStr(view, 0, "RIFF");
  view.setUint32(4, 36 + samples * 2, true);
  writeStr(view, 8, "WAVE");
  writeStr(view, 12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, SAMPLE_RATE, true);
  view.setUint32(28, SAMPLE_RATE * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  writeStr(view, 36, "data");
  view.setUint32(40, samples * 2, true);
  for (let i = 0; i < samples; i += 1) {
    const s = Math.max(-1, Math.min(1, synthSample(spec.id, i / SAMPLE_RATE, spec.durationSec, i)));
    view.setInt16(44 + i * 2, Math.round(s * 32767), true);
  }
  const blob = new Blob([buffer], { type: "audio/wav" });
  const url = typeof URL !== "undefined" && typeof URL.createObjectURL === "function" ? URL.createObjectURL(blob) : "";
  const entry = { url, sizeBytes: buffer.byteLength };
  urlCache.set(id, entry);
  return entry;
}

export function buildBuiltinAudioAsset(spec: BuiltinAudioSpec, displayName: string): StudioAsset {
  const { url, sizeBytes } = getBuiltinAudioUrl(spec.id);
  return {
    id: `builtin_${spec.id}`,
    name: `${displayName}.wav`,
    kind: "audio",
    path: `builtin://audio/${spec.id}.wav`,
    url,
    durationSec: spec.durationSec,
    width: 0,
    height: 0,
    fps: 0,
    hasAudio: true,
    channels: 1,
    sizeBytes,
  };
}

export function stopAudition(): void {
  if (activeAudio) {
    activeAudio.pause();
    activeAudio.currentTime = 0;
    activeAudio = null;
  }
  activeId = null;
}

export function auditionBuiltinAudio(id: string, onEnd?: () => void): boolean {
  if (activeId === id && activeAudio) {
    stopAudition();
    return false;
  }
  stopAudition();
  const { url } = getBuiltinAudioUrl(id);
  if (!url || typeof Audio === "undefined") return false;
  const audio = new Audio(url);
  audio.volume = 0.72;
  activeAudio = audio;
  activeId = id;
  audio.onended = () => {
    if (activeAudio === audio) {
      activeAudio = null;
      activeId = null;
    }
    onEnd?.();
  };
  void audio.play().catch(() => {
    stopAudition();
    onEnd?.();
  });
  return true;
}
