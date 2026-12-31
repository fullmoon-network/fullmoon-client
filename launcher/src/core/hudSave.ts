/* Persistence for the HUD editor's layout.
 *
 * `hud_set` is asynchronous, and the editor can issue several writes from one burst of arrow keys
 * or a drag. Two rules keep the screen honest: saves run in the order they were issued so the
 * newest full snapshot is the one that lands last, and a rejected save only rolls the editor back
 * when it is still the newest write. An older failure is superseded by the later snapshot, so it
 * must not replace the layout the user is still editing. */

export type HudSaveResult<T> =
  | { status: "saved" }
  | { status: "failed"; lastSaved: T | null }
  | { status: "superseded" };

export interface HudSaveQueue<T> {
  /** Record a layout read from, or reset on, disk as the rollback baseline. */
  confirm(value: T): void;
  /** Persist `value` after earlier saves, reporting failure only while it is the newest write. */
  write(value: T): Promise<HudSaveResult<T>>;
  /** Resolve once every save queued so far has settled. */
  idle(): Promise<void>;
}

export function createHudSaveQueue<T>(save: (value: T) => Promise<void>): HudSaveQueue<T> {
  let confirmed: T | null = null;
  let epoch = 0;
  let seq = 0;
  let tail: Promise<void> = Promise.resolve();

  return {
    confirm(value) {
      confirmed = value;
      epoch += 1;
    },
    write(value) {
      const myEpoch = epoch;
      const mySeq = ++seq;
      const result = tail.then(async (): Promise<HudSaveResult<T>> => {
        if (myEpoch !== epoch) return { status: "superseded" };
        try {
          await save(value);
        } catch {
          if (myEpoch !== epoch || mySeq !== seq) return { status: "superseded" };
          return { status: "failed", lastSaved: confirmed };
        }
        // A read or reset won the race while this save was in flight; its state is authoritative.
        if (myEpoch !== epoch) return { status: "superseded" };
        confirmed = value;
        return { status: "saved" };
      });
      tail = result.then(
        () => undefined,
        () => undefined,
      );
      return result;
    },
    idle() {
      return tail;
    },
  };
}
