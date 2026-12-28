/* Keyboard rules for the command palette (⌘K), kept out of the component so
 * the Korean-IME edge can be tested without a browser. */

import { composing, type KeyLike } from "./keys.ts";

export type PaletteKeyAction =
  | { type: "close" }
  | { type: "move"; cursor: number }
  | { type: "pick"; index: number };

/** Translate a key press into a palette action. `count` is the number of
 *  visible results; an empty or shrunk list never yields a negative cursor. */
export function paletteKey(
  e: KeyLike,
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
