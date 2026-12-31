/* Fullmoon Clip Studio — versioned `.fmproj` envelope + legacy project JSON.
 *
 * Native and browser persistence hand raw JSON across an IPC/storage boundary.
 * A truncated write, hand-edited file, or project from a newer build must be
 * rejected before it reaches normalizeProject() or the editor. Legacy bare
 * project JSON (the previous storage shape) and version 0 files migrate to v1.
 */
import { PROJECT_VERSION, normalizeProject } from "./model.ts";
import type { StudioProject } from "./types.ts";

export const PROJECT_FILE_EXTENSION = ".fmproj";
export const PROJECT_FILE_FORMAT = "fullmoon-studio-project";
export const PROJECT_FILE_VERSION = PROJECT_VERSION;

export type ProjectFileErrorCode =
  | "empty"
  | "malformed-json"
  | "unsupported-format"
  | "future-version"
  | "checksum-mismatch"
  | "partial"
  | "invalid-project";

export type ProjectFileDecodeResult =
  | { ok: true; project: StudioProject; legacy: boolean; migrated: boolean }
  | { ok: false; code: ProjectFileErrorCode; message: string };

const fail = (code: ProjectFileErrorCode, message: string): ProjectFileDecodeResult => ({
  ok: false,
  code,
  message,
});

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

/** Stable JSON used for the envelope checksum: object key order never
 *  changes the digest, while value/array changes always do. */
function canonicalJson(value: unknown): string {
  if (value === null || typeof value !== "object") return JSON.stringify(value) ?? "null";
  if (Array.isArray(value)) return `[${value.map((item) => canonicalJson(item)).join(",")}]`;
  const record = value as Record<string, unknown>;
  const entries = Object.keys(record)
    .filter((key) => record[key] !== undefined)
    .sort()
    .map((key) => `${JSON.stringify(key)}:${canonicalJson(record[key])}`);
  return `{${entries.join(",")}}`;
}

/** FNV-1a 32-bit integrity check over the canonical project payload. */
function projectChecksum(project: unknown): string {
  const text = canonicalJson(project);
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return `fnv1a32:${(hash >>> 0).toString(16).padStart(8, "0")}`;
}

function positiveInteger(value: unknown, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value) && value > 0
    ? Math.round(value)
    : fallback;
}

function boundedNumber(value: unknown, fallback: number, lo: number, hi: number): number {
  return typeof value === "number" && Number.isFinite(value)
    ? Math.min(hi, Math.max(lo, value))
    : fallback;
}

function validateProjectShape(raw: Record<string, unknown>): ProjectFileDecodeResult | null {
  const id = raw.id;
  if (id === undefined || id === null) return fail("partial", "project id is missing");
  if (typeof id !== "string" || !id.trim()) {
    return fail("invalid-project", "project id must be a non-empty string");
  }

  const tracks = raw.tracks;
  if (tracks === undefined) return fail("partial", "project tracks are missing");
  if (!Array.isArray(tracks)) return fail("invalid-project", "project tracks must be an array");
  for (let trackIndex = 0; trackIndex < tracks.length; trackIndex++) {
    const track = tracks[trackIndex];
    if (!isRecord(track)) return fail("invalid-project", `track ${trackIndex} must be an object`);
    if (track.id === undefined || track.id === null) {
      return fail("partial", `track ${trackIndex} id is missing`);
    }
    if (typeof track.id !== "string" || !track.id.trim()) {
      return fail("invalid-project", `track ${trackIndex} id must be a non-empty string`);
    }
    if (track.clips === undefined) return fail("partial", `track ${trackIndex} clips are missing`);
    if (!Array.isArray(track.clips)) {
      return fail("invalid-project", `track ${trackIndex} clips must be an array`);
    }
    for (let clipIndex = 0; clipIndex < track.clips.length; clipIndex++) {
      const clip = track.clips[clipIndex];
      if (!isRecord(clip)) {
        return fail("invalid-project", `track ${trackIndex} clip ${clipIndex} must be an object`);
      }
      if (clip.id === undefined || clip.id === null) {
        return fail("partial", `track ${trackIndex} clip ${clipIndex} id is missing`);
      }
      if (typeof clip.id !== "string" || !clip.id.trim()) {
        return fail("invalid-project", `track ${trackIndex} clip ${clipIndex} id must be a non-empty string`);
      }
    }
  }

  if (raw.assets !== undefined) {
    if (!Array.isArray(raw.assets)) return fail("invalid-project", "project assets must be an array");
    for (let assetIndex = 0; assetIndex < raw.assets.length; assetIndex++) {
      const asset = raw.assets[assetIndex];
      if (!isRecord(asset) || typeof asset.id !== "string" || !asset.id.trim()) {
        return fail("invalid-project", `asset ${assetIndex} must be an object with an id`);
      }
    }
  }
  if (raw.markers !== undefined && !Array.isArray(raw.markers)) {
    return fail("invalid-project", "project markers must be an array");
  }
  return null;
}

/** Decode an already-parsed JSON value. `legacy` means the bare project shape
 *  used before the `.fmproj` envelope; `migrated` means the schema version was
 *  older than PROJECT_VERSION (or absent). */
export function decodeProjectValue(
  value: unknown,
  now = new Date().toISOString(),
): ProjectFileDecodeResult {
  if (!isRecord(value)) return fail("invalid-project", "project file must be a JSON object");

  let rawProject: unknown = value;
  let legacy = true;

  if ("format" in value) {
    if (value.format !== PROJECT_FILE_FORMAT) {
      return fail("unsupported-format", `unsupported project file format: ${String(value.format)}`);
    }
    const fileVersion = value.version;
    if (typeof fileVersion !== "number" || !Number.isInteger(fileVersion) || fileVersion < 1) {
      return fail("invalid-project", "project file version must be a positive integer");
    }
    if (fileVersion > PROJECT_FILE_VERSION) {
      return fail(
        "future-version",
        `project file version ${fileVersion} is newer than supported version ${PROJECT_FILE_VERSION}`,
      );
    }
    if (!("project" in value) || !isRecord(value.project)) {
      return fail("partial", "project file envelope is missing its project payload");
    }
    // Older v1 envelopes had no checksum; verify it when present so a
    // truncated-but-parseable or bit-flipped payload cannot load silently.
    if (value.checksum !== undefined) {
      if (typeof value.checksum !== "string" || !/^fnv1a32:[0-9a-f]{8}$/i.test(value.checksum)) {
        return fail("invalid-project", "project file checksum is malformed");
      }
      if (projectChecksum(value.project) !== value.checksum.toLowerCase()) {
        return fail("checksum-mismatch", "project file checksum does not match its payload");
      }
    }
    rawProject = value.project;
    legacy = false;
  } else if ("project" in value && !("tracks" in value) && !("id" in value)) {
    return fail("partial", "project file envelope is missing its format marker");
  }

  if (!isRecord(rawProject)) return fail("invalid-project", "project payload must be a JSON object");

  const rawVersion = rawProject.version;
  if (rawVersion !== undefined && rawVersion !== null) {
    if (typeof rawVersion !== "number" || !Number.isInteger(rawVersion) || rawVersion < 0) {
      return fail("invalid-project", "project version must be a non-negative integer");
    }
    if (rawVersion > PROJECT_VERSION) {
      return fail(
        "future-version",
        `project version ${rawVersion} is newer than supported version ${PROJECT_VERSION}`,
      );
    }
  }
  const version = typeof rawVersion === "number" ? rawVersion : 0;
  const migrated = version < PROJECT_VERSION;

  const shapeError = validateProjectShape(rawProject);
  if (shapeError) return shapeError;

  let cloned: Record<string, unknown>;
  try {
    cloned = JSON.parse(JSON.stringify(rawProject)) as Record<string, unknown>;
  } catch {
    return fail("invalid-project", "project payload is not serializable JSON");
  }

  cloned.version = PROJECT_VERSION;
  cloned.id = (cloned.id as string).trim();
  const width = positiveInteger(cloned.width, 1920);
  const height = positiveInteger(cloned.height, 1080);
  cloned.width = width;
  cloned.height = height;
  cloned.fps = Math.round(boundedNumber(cloned.fps, 60, 15, 60));
  const aspect = cloned.aspect;
  cloned.aspect = aspect === "9:16" || aspect === "16:9"
    ? aspect
    : height > width
      ? "9:16"
      : "16:9";
  cloned.lowSpec = cloned.lowSpec === true;
  cloned.snap = typeof cloned.snap === "boolean" ? cloned.snap : true;
  cloned.autoCrossfade = typeof cloned.autoCrossfade === "boolean" ? cloned.autoCrossfade : true;
  cloned.sourceClipId = typeof cloned.sourceClipId === "string" ? cloned.sourceClipId : null;
  cloned.assets = Array.isArray(cloned.assets) ? cloned.assets : [];
  cloned.tracks = Array.isArray(cloned.tracks) ? cloned.tracks : [];
  cloned.markers = Array.isArray(cloned.markers) ? cloned.markers : [];
  const name = typeof cloned.name === "string" ? cloned.name.trim() : "";
  cloned.name = name || "Untitled project";
  const createdAt = typeof cloned.createdAt === "string" ? cloned.createdAt.trim() : "";
  cloned.createdAt = createdAt || now;
  const updatedAt = typeof cloned.updatedAt === "string" ? cloned.updatedAt.trim() : "";
  cloned.updatedAt = updatedAt || now;

  const project = normalizeProject(cloned as unknown as StudioProject);
  // Preview URLs are session-scoped blob/asset handles. Persisted files must
  // not resurrect a dead handle after reload; the editor resolves them again.
  for (const asset of project.assets) delete asset.url;
  return { ok: true, project, legacy, migrated };
}

/** Parse a project file string — either a `.fmproj` envelope or legacy bare
 *  project JSON — without throwing on corrupt/truncated content. */
export function decodeProjectFile(raw: string, now?: string): ProjectFileDecodeResult {
  if (typeof raw !== "string" || !raw.trim()) return fail("empty", "project file is empty");
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return fail("malformed-json", "project file is not valid JSON (truncated or corrupted)");
  }
  return decodeProjectValue(parsed, now);
}

/** Serialize a canonical `.fmproj` envelope for storage/export. */
export function encodeProjectFile(project: StudioProject): string {
  const decoded = decodeProjectValue(project);
  if (!decoded.ok) {
    throw new Error(`cannot encode project file (${decoded.code}): ${decoded.message}`);
  }
  return JSON.stringify(
    {
      format: PROJECT_FILE_FORMAT,
      version: PROJECT_FILE_VERSION,
      checksum: projectChecksum(decoded.project),
      project: decoded.project,
    },
    null,
    2,
  );
}

export const RECOVERY_MAX_AGE_MS = 7 * 86400_000;
export const STUDIO_DRAFT_KEY_PREFIX = "pinion.studio.draft.";

/** A snapshot is only worth offering while it is decodable, inside the 7-day
 *  window, and actually contains clips (an empty draft would pop a dialog for
 *  nothing). The probe and the dead-draft pruner share this predicate. */
function isRecoverableSnapshot(
  project: StudioProject,
  nowMs: number,
  maxAgeMs: number,
): boolean {
  const updatedMs = new Date(project.updatedAt).getTime();
  if (!Number.isFinite(updatedMs)) return false;
  if (nowMs - updatedMs >= maxAgeMs) return false;
  if (!project.tracks.some((track) => track.clips.length > 0)) return false;
  return true;
}

/** A snapshot that is not newer than the saved project would roll a newer
 *  store revision back if restored (e.g. the save completed but its recovery
 *  clear was interrupted); it must never be offered. */
function isSupersededBySaved(
  project: StudioProject,
  savedStamps: Readonly<Record<string, string>>,
): boolean {
  const savedAt = savedStamps[project.id];
  if (!savedAt) return false;
  const savedMs = new Date(savedAt).getTime();
  const snapshotMs = new Date(project.updatedAt).getTime();
  return Number.isFinite(savedMs) && Number.isFinite(snapshotMs) && savedMs >= snapshotMs;
}

/** Split local `.fmproj` drafts into still-offerable snapshots and keys that
 *  can never be recovered again (undecodable, empty, past the recovery window,
 *  or superseded by a saved project when `savedStamps` is supplied). Callers
 *  delete `deadKeys` so storage quota is not slowly eaten by drafts the
 *  recovery probe would ignore forever. */
export function pruneDeadDrafts(
  draftEntries: ReadonlyArray<{ key: string; raw: string }>,
  nowMs = Date.now(),
  maxAgeMs = RECOVERY_MAX_AGE_MS,
  savedStamps: Readonly<Record<string, string>> = {},
): { live: Array<{ key: string; raw: string }>; deadKeys: string[] } {
  const live: Array<{ key: string; raw: string }> = [];
  const deadKeys: string[] = [];
  for (const entry of draftEntries) {
    if (!entry.key.startsWith(STUDIO_DRAFT_KEY_PREFIX)) continue;
    const decoded = decodeProjectFile(entry.raw);
    if (
      decoded.ok &&
      isRecoverableSnapshot(decoded.project, nowMs, maxAgeMs) &&
      !isSupersededBySaved(decoded.project, savedStamps)
    ) {
      live.push(entry);
    } else {
      deadKeys.push(entry.key);
    }
  }
  return { live, deadKeys };
}

export interface RecoveryCandidate {
  project: StudioProject;
  source: "core" | "draft";
  /** Exact localStorage key when the candidate came from a draft slot. */
  draftKey?: string;
}

/** Stamp a recovery snapshot with the save time, matching Rust's
 *  `save_recovery_in` behavior so the 7-day recovery window reflects the
 *  autosave, not the last manual save. */
export function snapshotProjectForRecovery(
  project: StudioProject,
  at = new Date().toISOString(),
): StudioProject {
  const decoded = decodeProjectValue({ ...project, updatedAt: at }, at);
  if (!decoded.ok) {
    throw new Error(`cannot snapshot project for recovery (${decoded.code}): ${decoded.message}`);
  }
  return decoded.project;
}

/** Pick the newest valid recovery candidate. A corrupt/partial/future core
 *  slot never blocks a valid local draft, and stale or empty snapshots are
 *  ignored instead of popping a misleading recovery dialog. */
export function pickRecoveryCandidate(
  coreValue: unknown,
  draftEntries: ReadonlyArray<{ key: string; raw: string }>,
  nowMs = Date.now(),
  maxAgeMs = RECOVERY_MAX_AGE_MS,
  savedStamps: Readonly<Record<string, string>> = {},
): RecoveryCandidate | null {
  const candidates: RecoveryCandidate[] = [];
  const consider = (project: StudioProject, source: "core" | "draft", draftKey?: string) => {
    if (!isRecoverableSnapshot(project, nowMs, maxAgeMs)) return;
    if (isSupersededBySaved(project, savedStamps)) return;
    candidates.push({ project, source, draftKey });
  };

  if (coreValue !== null && coreValue !== undefined) {
    const decoded = decodeProjectValue(coreValue);
    if (decoded.ok) consider(decoded.project, "core");
  }
  for (const entry of draftEntries) {
    if (!entry.key.startsWith(STUDIO_DRAFT_KEY_PREFIX)) continue;
    const decoded = decodeProjectFile(entry.raw);
    if (decoded.ok) consider(decoded.project, "draft", entry.key);
  }

  candidates.sort((a, b) => {
    const at = new Date(a.project.updatedAt).getTime();
    const bt = new Date(b.project.updatedAt).getTime();
    if (bt !== at) return bt - at;
    if (a.source === b.source) return 0;
    return a.source === "core" ? -1 : 1;
  });
  return candidates[0] ?? null;
}
