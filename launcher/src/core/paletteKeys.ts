/* Keyboard rules for the command palette (⌘K), kept out of the component so
 * the Korean-IME edge can be tested without a browser.
 *
 * While the OS is composing Hangul, Enter confirms the composition and Escape
 * cancels it. Treating those keys as palette shortcuts would run whatever
 * result happens to be highlighted (for example launching the game) the
 * moment the player finishes typing. */

export interface PaletteKeyEvent {
  key: string;
  isComposing?: boolean;
  keyCode?: number;
  nativeEvent?: { isComposing?: boolean };
}

export type PaletteKeyAction =
  | { type: "close" }
  | { type: "move"; cursor: number }
  | { type: "pick"; index: number };

/** True while an IME owns the keyboard (Hangul, Japanese, Chinese, …). */
export function composing(e: PaletteKeyEvent): boolean {
  return Boolean(e.nativeEvent?.isComposing || e.isComposing || e.keyCode === 229);
}

/** Translate a key press into a palette action. `count` is the number of
 *  visible results; an empty or shrunk list never yields a negative cursor. */
export function paletteKey(
  e: PaletteKeyEvent,
  count: number,
  cursor: number,
): PaletteKeyAction | null {
  if (composing(e)) return null;
  const last = Math.max(0, count - 1);
  const at = Math.min(Math.max(cursor, 0), last);
  switch (e.key) {
    case "Escape":
      return { type: "close" };
    case "ArrowDown":
      return { type: "move", cursor: count ? Math.min(at + 1, last) : 0 };
    case "ArrowUp":
      return { type: "move", cursor: count ? Math.max(at - 1, 0) : 0 };
    case "Enter":
      return count ? { type: "pick", index: at } : null;
    default:
      return null;
  }
}
