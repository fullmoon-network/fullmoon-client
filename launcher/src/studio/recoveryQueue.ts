/* Fullmoon Clip Studio — serialized recovery-slot writes.
 *
 * Autosave debounce, unmount flush, project switches, and manual save can
 * overlap. Tauri IPC/storage writes are asynchronous, so an older snapshot
 * must not finish after a newer one or recreate a slot that Save just cleared.
 */
export interface RecoveryQueue<T> {
  save(snapshot: T): Promise<void>;
  clear(): Promise<void>;
  idle(): Promise<void>;
}

export function createRecoveryQueue<T>(
  save: (snapshot: T) => Promise<void>,
  clear: () => Promise<void>,
): RecoveryQueue<T> {
  let tail: Promise<void> = Promise.resolve();
  const enqueue = (task: () => Promise<void>): Promise<void> => {
    const run = tail.catch(() => {}).then(task);
    tail = run;
    return run;
  };
  return {
    save: (snapshot) => enqueue(() => save(snapshot)),
    clear: () => enqueue(clear),
    idle: () => tail.catch(() => {}),
  };
}
