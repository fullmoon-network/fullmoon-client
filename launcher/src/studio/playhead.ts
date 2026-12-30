import { useSyncExternalStore } from "react";

/** Frame-rate independent transport clock.
 *
 * Playback advances the playhead up to 60 times per second. Keeping that value
 * outside React state means the 64-track timeline, media bin and inspector do
 * not re-render while playing; only the tiny subscribers (ruler timecode,
 * playhead line, preview stage) wake up on each tick.
 */
export interface PlayheadClock {
  get(): number;
  set(time: number): void;
  subscribe(listener: () => void): () => void;
}

export function createPlayheadClock(initial = 0): PlayheadClock {
  let value = initial;
  const listeners = new Set<() => void>();
  return {
    get: () => value,
    set(time: number) {
      if (time === value) return;
      value = time;
      for (const listener of [...listeners]) listener();
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

export function usePlayhead(clock: PlayheadClock): number {
  return useSyncExternalStore(clock.subscribe, clock.get, clock.get);
}
