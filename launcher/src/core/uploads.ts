import type { Edit } from "./video";
import type { ClipGame } from "./bindings";

export interface Publication {
  edit: Edit;
  /** absent on jobs queued before v2 (they were Minecraft) */
  game?: ClipGame;
  server: string;
  world: string;
  map?: string;
  gameMode?: string;
  clipStartUtc?: string;
  matchId?: string;
  title: string;
}
/* The part of a publication the queue may amend after a metadata rejection.
   The launcher never sends a description; these are the metadata fields the
   server validates (title empty means the automatic title). PUBG carries map
   and mode instead of a Minecraft server/world pair. */
export interface Fields {
  server: string;
  world: string;
  title: string;
  map?: string;
  gameMode?: string;
}
export interface Job {
  id: string;
  publication: Publication;
  state: "queued" | "working" | "stopping" | "failed" | "cancelled" | "done";
  percent: number;
  error?: string;
  url?: string;
  /* The exact metadata the server rejected, so an unchanged retry stays
     blocked while an edited title/server/world may retry from the same row. */
  rejected?: Fields;
  /* A 429 cooldown in epoch ms; no attempt may be posted before this instant. */
  retryAt?: number;
}
interface Transport {
  publish(
    job: string,
    publication: Publication,
    report: (percent: number) => void,
  ): Promise<string>;
  cancel(job: string): Promise<void>;
}
const key = "clips.uploads.v2";
const shareUrl = /^https:\/\/fullmoon\.ink\/clips\/clp_[0-9a-f]{16}$/i;
const DEFAULT_RATE_WAIT_S = 60;
const MAX_RATE_WAIT_S = 600;
export const pending = (job: Job) =>
  ["queued", "working", "stopping"].includes(job.state);
/* A 413 at the smallest cap means another retry would encode and post the
   same size again; only a shorter trim can get under the server cap. */
export const limitExhausted = (job: Job) =>
  job.error === "limit" && job.publication.edit.cap <= 8;
const fieldsOf = (publication: Publication): Fields => {
  const fields: Fields = {
    server: publication.server.trim(),
    world: publication.world.trim(),
    title: publication.title.trim(),
  };
  if (publication.game === "pubg") {
    fields.map = (publication.map ?? "").trim();
    fields.gameMode = (publication.gameMode ?? "").trim();
  }
  return fields;
};
const sameFields = (a: Fields, b: Fields) =>
  a.server === b.server &&
  a.world === b.world &&
  a.title === b.title &&
  (a.map ?? "") === (b.map ?? "") &&
  (a.gameMode ?? "") === (b.gameMode ?? "");
/* A 400/415 metadata rejection is deterministic until one of the editable
   fields changes; retrying the same fields would repeat the rejected post. */
export const metadataRejected = (job: Job) =>
  job.error === "metadata" &&
  sameFields(job.rejected ?? fieldsOf(job.publication), fieldsOf(job.publication));
/* Mirror the Rust and server bounds, counted in UTF-16 code units after the
   same trim; an empty title is valid and asks for the automatic title. */
export const validFields = (
  fields: Fields,
  game: ClipGame = "minecraft",
): boolean => {
  const title = fields.title.trim();
  if (game === "pubg") {
    const map = (fields.map ?? "").trim();
    const gameMode = (fields.gameMode ?? "").trim();
    return (
      map.length >= 1 &&
      map.length <= 60 &&
      gameMode.length >= 1 &&
      gameMode.length <= 40 &&
      title.length <= 80
    );
  }
  const server = fields.server.trim();
  const world = fields.world.trim();
  return (
    server.length >= 1 &&
    server.length <= 40 &&
    world.length >= 1 &&
    world.length <= 60 &&
    title.length <= 80
  );
};
/* A 429 must not be re-posted immediately: wait out Retry-After when the
   endpoint sends one (1..600 s) and one minute otherwise. */
export const cooldownRemaining = (job: Job, now = Date.now()) =>
  job.error === "rate" && typeof job.retryAt === "number"
    ? Math.max(0, job.retryAt - now)
    : 0;
const errors = [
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
];
function failure(raw: string, now: number): Pick<Job, "error" | "retryAt"> {
  const rate = /^rate(?::(\d+))?$/.exec(raw);
  if (rate) {
    const wait = Math.min(
      Math.max(Number(rate[1] ?? DEFAULT_RATE_WAIT_S), 1),
      MAX_RATE_WAIT_S,
    );
    return { error: "rate", retryAt: now + wait * 1000 };
  }
  return {
    error: errors.includes(raw) ? raw : "network",
    retryAt: undefined,
  };
}

// Never replay a non-idempotent POST following a crash or a lost response.
// Only a deliberate retry may post an interrupted job, even after reconnecting.
export function createQueue(
  transport: Transport,
  storage?: Pick<Storage, "getItem" | "setItem">,
  now: () => number = Date.now,
) {
  let jobs: Job[] = [];
  try {
    const saved: Job[] = JSON.parse(storage?.getItem(key) ?? "[]");
    jobs = saved
      .filter((j) => j.publication?.edit?.id && j.id)
      .map((j) => {
        if (j.state === "done" && j.url && shareUrl.test(j.url)) return j;
        /* A deliberate cancellation stays a cancellation across a restart;
           only an in-flight or unknown failure reads as interrupted. */
        if (j.state === "cancelled")
          return {
            ...j,
            url: undefined,
            error: undefined,
            rejected: undefined,
            retryAt: undefined,
            state: "cancelled",
          };
        const error = errors.includes(j.error ?? "") ? j.error : "interrupted";
        return {
          ...j,
          url: undefined,
          state: "failed",
          error,
          /* An old metadata failure has no recorded snapshot: use its stored
             fields so only an actual edit unlocks the retry. */
          rejected:
            error === "metadata"
              ? (j.rejected ?? fieldsOf(j.publication))
              : undefined,
          retryAt: error === "rate" ? j.retryAt : undefined,
        };
      });
  } catch {
    /* Unavailable storage must not block this session. */
  }
  const listeners = new Set<() => void>();
  function update(next: Job[], persist = true) {
    jobs = next;
    if (persist) {
      try {
        storage?.setItem(key, JSON.stringify(jobs));
      } catch {
        /* session only */
      }
    }
    listeners.forEach((fn) => fn());
  }
  function patch(id: string, values: Partial<Job>, persist = true) {
    update(
      jobs.map((j) => (j.id === id ? { ...j, ...values } : j)),
      persist,
    );
  }
  let active: string | undefined;
  async function pump() {
    if (active) return;
    const job = jobs.find((j) => j.state === "queued");
    if (!job) return;
    const { id, publication } = job;
    active = id;
    patch(id, { state: "working", rejected: undefined, retryAt: undefined });
    const attempt = crypto.randomUUID();
    let ready = false;
    const stop = () =>
      transport.cancel(attempt).catch(() => {
        if (active === id) patch(id, { state: "working" });
      });
    const cancelThis = () => {
      if (ready) void stop();
    };
    cancelActive = cancelThis;
    try {
      const url = await transport.publish(attempt, publication, (percent) => {
        if (active !== id || cancelActive !== cancelThis) return;
        const stopping = jobs.find((j) => j.id === id)?.state === "stopping";
        if (!ready && stopping) void stop();
        ready = true;
        patch(id, { percent: Math.max(0, Math.min(percent, 99)) }, false);
      });
      if (!shareUrl.test(url)) throw "network";
      patch(id, { state: "done", url, percent: 100 });
    } catch (e) {
      const raw = String(e);
      patch(
        id,
        raw === "cancelled"
          ? { state: "cancelled" }
          : {
              state: "failed",
              ...failure(raw, now()),
              ...(raw === "metadata"
                ? { rejected: fieldsOf(publication) }
                : {}),
            },
      );
    } finally {
      active = undefined;
      void pump();
    }
  }
  let cancelActive = () => {};
  return {
    snapshot: () => jobs,
    subscribe(fn: () => void) {
      listeners.add(fn);
      return () => {
        listeners.delete(fn);
      };
    },
    add(publication: Publication) {
      const id = crypto.randomUUID();
      update([...jobs, { id, publication, state: "queued", percent: 0 }]);
      void pump();
      return id;
    },
    cancel(j: Job) {
      const current = jobs.find((x) => x.id === j.id);
      if (current?.state === "queued") patch(j.id, { state: "cancelled" });
      if (current?.state === "working") {
        patch(j.id, { state: "stopping" });
        cancelActive();
      }
    },
    retry(j: Job, changes?: Partial<Fields>) {
      const current = jobs.find((x) => x.id === j.id);
      if (!current || pending(current) || current.state === "done") return false;
      const game = current.publication.game ?? "minecraft";
      const fields: Fields = {
        server: (changes?.server ?? current.publication.server).trim(),
        world: (changes?.world ?? current.publication.world).trim(),
        title: (changes?.title ?? current.publication.title).trim(),
        ...(game === "pubg"
          ? {
              map: (changes?.map ?? current.publication.map ?? "").trim(),
              gameMode: (
                changes?.gameMode ??
                current.publication.gameMode ??
                ""
              ).trim(),
            }
          : {}),
      };
      if (!validFields(fields, game)) return false;
      const publication = { ...current.publication, ...fields };
      const candidate: Job = {
        ...current,
        rejected: current.rejected ?? fieldsOf(current.publication),
        publication,
      };
      if (
        limitExhausted(candidate) ||
        metadataRejected(candidate) ||
        cooldownRemaining(candidate, now()) > 0
      )
        return false;
      const { edit } = publication;
      const cap =
        current.error !== "limit"
          ? edit.cap
          : edit.cap > 25
            ? 25
            : edit.cap > 10
              ? 10
              : 8;
      patch(current.id, {
        state: "queued",
        error: undefined,
        percent: 0,
        rejected: undefined,
        retryAt: undefined,
        publication: { ...publication, edit: { ...edit, cap } },
      });
      void pump();
      return true;
    },
    dismiss(j: Job) {
      if (!pending(j)) update(jobs.filter((x) => x !== j));
    },
  };
}
