/* Chroma-key math shared with the preview SVG filter.
 *
 * FFmpeg's `chromakey` filter negotiates YUVA444P, so swscale converts RGB to
 * limited-range BT.601 (Y 16..235, UV 16..240), while the filter derives its
 * integer key UV with RGB_TO_U/RGB_TO_V fixed-point rounding centered at 128.
 * Per pixel it averages sqrt((dU^2 + dV^2) / (2 * 255^2)) over a 3x3
 * neighbourhood and ramps `(distance - similarity) / blend` into alpha.
 *
 * SVG filters work in sRGB and clamp each primitive to 0..1. The matrix below
 * encodes 0.5 + dU/2 in R and 0.5 + dV/2 in G, the table maps each encoded
 * channel to dU^2/2 or dV^2/2, and the next matrix sums them to the squared
 * Euclidean distance. A gamma transfer takes the root, Gaussian blur stands in
 * for the 3x3 neighbourhood mean (feConvolveMatrix drops video to ~8 fps),
 * and a linear transfer applies the same similarity/blend ramp as Rust.
 */
export type ChromaKeyRamp = { slope: string; intercept: string };

const U_COEFF = [-0.1482234, -0.2909925, 0.4392157] as const;
const V_COEFF = [0.4392157, -0.3677882, -0.0714275] as const;

function fixnum(value: number): number {
  return Math.round(value * 1024);
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function hexChannels(color: string): [number, number, number] {
  const value = Number.parseInt(color.replace("#", "").slice(0, 6), 16);
  if (!Number.isFinite(value)) return [0, 255, 0];
  return [(value >> 16) & 255, (value >> 8) & 255, value & 255];
}

/* Matches FFmpeg's RGB_TO_U/RGB_TO_V macros from vf_chromakey.c. */
export function ffmpegChromaKeyUV(color: string): [number, number] {
  const [r, g, b] = hexChannels(color);
  const u = ((-fixnum(0.16874) * r - fixnum(0.33126) * g + fixnum(0.5) * b + 511) >> 10) + 128;
  const v = ((fixnum(0.5) * r - fixnum(0.41869) * g - fixnum(0.08131) * b + 511) >> 10) + 128;
  return [clamp(u, 0, 255), clamp(v, 0, 255)];
}

/* feColorMatrix values: R = 0.5 + dU/2, G = 0.5 + dV/2, B = 0, A = 1.
 * The 0.5 scale keeps both signed deltas inside the SVG 0..1 channel range. */
export function chromaKeyMatrix(color: string): string {
  const [uKey, vKey] = ffmpegChromaKeyUV(color);
  const uOffset = 0.5 + 0.5 * (-(uKey - 128) / 255);
  const vOffset = 0.5 + 0.5 * (-(vKey - 128) / 255);
  return [
    U_COEFF[0] * 0.5, U_COEFF[1] * 0.5, U_COEFF[2] * 0.5, 0, uOffset,
    V_COEFF[0] * 0.5, V_COEFF[1] * 0.5, V_COEFF[2] * 0.5, 0, vOffset,
    0, 0, 0, 0, 0,
    0, 0, 0, 0, 1,
  ].map((value) => value.toFixed(7)).join(" ");
}

/* tableValues maps encoded x to 0.5 * (2x - 1)^2 = dU^2/2 (or dV^2/2). */
export const CHROMA_SQUARE_TABLE = Array.from({ length: 129 }, (_, i) => {
  const delta = (i / 128) * 2 - 1;
  return (0.5 * delta * delta).toFixed(6);
}).join(" ");

/** Linear feComponentTransfer ramp matching chromakey's similarity/blend. */
export function chromaKeyRamp(similarity: number, blend: number): ChromaKeyRamp {
  const threshold = clamp(similarity, 0.01, 0.8);
  const feather = Math.max(0.0001, clamp(blend, 0, 1));
  return {
    slope: (1 / feather).toFixed(7),
    intercept: (-threshold / feather).toFixed(7),
  };
}
