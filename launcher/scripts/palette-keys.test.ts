/* Keyboard contract for the ⌘K command palette. The behavioural half lives in
   src/core/paletteKeys.ts; this also pins the palette wiring so a refactor
   cannot drop the IME guard. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import { composing } from "../src/core/keys.ts";
import { paletteKey } from "../src/core/paletteKeys.ts";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const palette = source("src/components/CommandPalette.tsx");
const accounts = source("src/screens/Accounts.tsx");

const press = (key: string, extra: Record<string, unknown> = {}) => ({
  key,
  ...extra,
});

test("Hangul IME composition owns Enter, Escape and arrows until it ends", () => {
  assert.equal(composing(press("Enter", { nativeEvent: { isComposing: true } })), true);
  assert.equal(composing(press("Enter", { isComposing: true })), true);
  assert.equal(composing(press("Enter", { keyCode: 229 })), true);
  assert.equal(composing(press("Enter", { nativeEvent: { isComposing: false } })), false);
  assert.equal(composing(press("Enter")), false);
  for (const key of ["Enter", "Escape", "ArrowDown", "ArrowUp"]) {
    assert.equal(
      paletteKey(press(key, { nativeEvent: { isComposing: true } }), 3, 0),
      null,
      `${key} during composition must be left to the IME`,
    );
  }
  assert.deepEqual(
    paletteKey(press("Enter", { nativeEvent: { isComposing: false } }), 3, 1),
    { type: "pick", index: 1 },
  );
});

test("arrows clamp an empty or shrunk result list instead of going negative", () => {
  assert.deepEqual(paletteKey(press("ArrowDown"), 0, 0), { type: "move", cursor: 0 });
  assert.deepEqual(paletteKey(press("ArrowUp"), 0, 0), { type: "move", cursor: 0 });
  assert.deepEqual(paletteKey(press("ArrowDown"), 3, 2), { type: "move", cursor: 2 });
  assert.deepEqual(paletteKey(press("ArrowUp"), 3, 0), { type: "move", cursor: 0 });
  assert.deepEqual(paletteKey(press("ArrowDown"), 3, 9), { type: "move", cursor: 2 });
  assert.equal(paletteKey(press("Enter"), 0, 0), null);
  assert.deepEqual(paletteKey(press("Enter"), 3, 7), { type: "pick", index: 2 });
  assert.deepEqual(paletteKey(press("Escape"), 3, 0), { type: "close" });
  assert.equal(paletteKey(press("a"), 3, 0), null);
});

test("the ⌘K palette routes its keys through the IME-safe helper", () => {
  assert.match(palette, /paletteKey\(e, shown\.length, cursor\)/);
  assert.match(palette, /if \(act\.type === "close"\) onClose\(\)/);
  assert.match(palette, /else if \(act\.type === "move"\)/);
  assert.match(palette, /else pick\(shown\[act\.index\]\)/);
  assert.doesNotMatch(palette, /e\.key === "Enter" && shown\[cursor\]/);
  assert.doesNotMatch(palette, /Math\.min\(c \+ 1, shown\.length - 1\)/);
});

test("the offline account name leaves a composing Enter to the IME", () => {
  assert.match(accounts, /if \(composing\(e\) \|\| e\.key !== "Enter"\) return;/);
  assert.match(accounts, /void addOffline\(\);/);
  assert.doesNotMatch(accounts, /e\.key === "Enter" && void addOffline\(\)/);
});

test("Escape closes the open palette even after focus leaves the search input", () => {
  assert.match(palette, /window\.addEventListener\("keydown", onKey\)/);
  assert.match(palette, /if \(composing\(e\) \|\| e\.key !== "Escape"\) return;/);
  assert.match(palette, /if \(inputRef\.current\?\.contains\(e\.target as Node\)\) return;/);
  assert.match(palette, /window\.removeEventListener\("keydown", onKey\)/);
});
