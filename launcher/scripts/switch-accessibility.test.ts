/* Every role=switch control needs an accessible name, not just a visible
 * label in a sibling element. The shared Toggle takes the name from its
 * caller; this pins both the primitive and all current call sites. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("the shared switch exposes role, state and a caller-supplied name", () => {
  const ui = source("src/components/ui.tsx");
  const toggle = ui.slice(
    ui.indexOf("export function Toggle("),
    ui.indexOf("/* ── Segmented"),
  );
  assert.ok(toggle.length > 0, "Toggle is missing");
  assert.match(toggle, /type="button"/);
  assert.match(toggle, /role="switch"/);
  assert.match(toggle, /aria-checked=\{checked\}/);
  assert.match(toggle, /aria-label=\{label\}/);
  assert.match(toggle, /label: string;/);
});

test("every launcher switch supplies an accessible name", () => {
  const files = [
    "src/screens/Clips.tsx",
    "src/screens/Mods.tsx",
    "src/screens/Settings.tsx",
    "src/widgets/HudEditor.tsx",
  ];
  let count = 0;
  for (const file of files) {
    const text = source(file);
    for (const match of text.matchAll(/<Toggle[\s\S]*?\/>/g)) {
      count++;
      assert.match(match[0], /\blabel=/, `${file} has an unnamed Toggle`);
    }
  }
  assert.ok(count >= 5, `expected the five known switches, found ${count}`);
  const clips = source("src/screens/Clips.tsx");
  assert.match(clips, /label=\{t\("clips\.enabled"\)\}/);
  assert.match(clips, /label=\{t\("clips\.automatic"\)\}/);
});
