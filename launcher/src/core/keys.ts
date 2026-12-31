/* Shared keyboard guards. While an OS IME (Hangul, Japanese, Chinese, …) is
 * composing, Enter confirms the composition and Escape cancels it — treating
 * those keys as app shortcuts would fire an action the moment the player
 * finishes typing. */

export interface KeyLike {
  key: string;
  isComposing?: boolean;
  keyCode?: number;
  nativeEvent?: { isComposing?: boolean };
}

/** True while an IME owns the keyboard. React exposes the DOM flag on
 *  `nativeEvent`; `keyCode === 229` covers browsers that only send the legacy
 *  marker. */
export function composing(e: KeyLike): boolean {
  return Boolean(e.nativeEvent?.isComposing || e.isComposing || e.keyCode === 229);
}
