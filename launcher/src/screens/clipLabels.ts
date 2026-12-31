import type { ClipGame, ClipObsState } from "../core/bindings";

export type Translate = (path: string, vars?: Record<string, string | number>) => string;

const OBS_STATES: readonly ClipObsState[] = ["connected", "disconnected", "error"];
const GAMES: readonly ClipGame[] = ["minecraft", "pubg"];
const KINDS = [
  "kill",
  "knock",
  "headshot",
  "chicken_dinner",
  "death",
  "clutch",
  "advancement",
  "boss",
  "casino",
  "rare_drop",
  "highlight",
] as const;
const UPLOAD_ERRORS = [
  "token",
  "vault",
  "limit",
  "metadata",
  "rate",
  "encode",
  "network",
  "unavailable",
  "interrupted",
  "busy",
] as const;
const UPLOAD_STATES = ["queued", "working", "stopping", "failed", "cancelled", "done"] as const;
const CONNECT_ERRORS = ["badToken", "vault", "linkError"] as const;

/** Never hand an unknown core enum to `t()`: the raw i18n path would be
 *  rendered verbatim (e.g. "clips.obs.connecting"). */
export function clipObsLabel(t: Translate, state: unknown): string {
  const safe = OBS_STATES.includes(state as ClipObsState)
    ? (state as ClipObsState)
    : "disconnected";
  return t(`clips.obs.${safe}`);
}

export function clipGameLabel(t: Translate, game: unknown): string {
  return t(
    GAMES.includes(game as ClipGame)
      ? `clips.games.${game as ClipGame}`
      : "clips.games.other",
  );
}

export function clipKindLabel(t: Translate, kind: unknown): string {
  return t(
    (KINDS as readonly string[]).includes(kind as string)
      ? `clips.kinds.${kind as string}`
      : "clips.kinds.highlight",
  );
}

export function clipConnectionErrorLabel(t: Translate, error: unknown): string {
  return t(
    (CONNECT_ERRORS as readonly string[]).includes(error as string)
      ? `clips.${error as string}`
      : "clips.linkError",
  );
}

/** The upload row's status key, resolved from whitelists so a persisted or
 *  future error string can never render as an i18n path or raw core wording. */
export function clipJobStatusKey(
  job: { state: string; percent: number; error?: string },
  gameState: string,
  cooling = false,
): string {
  const active = job.state === "working";
  if (active && !job.percent && ["starting", "running"].includes(gameState))
    return "clips.deferred";
  if (active && job.percent) return "clips.sending";
  if (job.error === "limit") return "clips.tooLarge";
  if (job.error === "rate") return cooling ? "clips.rateWait" : "clips.rateReady";
  if (job.error && (UPLOAD_ERRORS as readonly string[]).includes(job.error))
    return `clips.${job.error}`;
  if ((UPLOAD_STATES as readonly string[]).includes(job.state))
    return `clips.${job.state}`;
  return "clips.failed";
}
