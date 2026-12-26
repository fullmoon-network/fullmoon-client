import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const css = readFileSync(fileURLToPath(new URL("../src/styles/shell.css", import.meta.url)), "utf8");
const ui = readFileSync(fileURLToPath(new URL("../src/styles/ui.css", import.meta.url)), "utf8");
const dock = readFileSync(fileURLToPath(new URL("../src/components/PlayDock.tsx", import.meta.url)), "utf8");
const backdrop = readFileSync(
  fileURLToPath(new URL("../src/widgets/AtmosphericBackdrop.tsx", import.meta.url)),
  "utf8",
);

const rule = (selector: string) => {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = css.match(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`));
  assert.ok(match, `${selector} rule is missing`);
  return match[1];
};

test("the atmospheric backdrop is painted behind every launcher surface", () => {
  assert.match(rule(".app"), /\bisolation:\s*isolate\s*;/);
  assert.match(rule(".game-backdrop"), /\bz-index:\s*-1\s*;/);
});

test("the atmospheric backdrop has one restrained accent bloom", () => {
  assert.equal(backdrop.match(/className="nebula-layer/g)?.length, 1);
  assert.doesNotMatch(css, /\.nebula-(?:indigo|cyan)\b/);
});

test("content screens reserve dock space instead of letting it cover the page", () => {
  assert.match(rule(".content"), /\bmin-height:\s*0\s*;/);
  assert.doesNotMatch(rule(".dock"), /position:\s*fixed\s*;/);
  assert.match(rule(".dock-flow"), /\bflex:\s*none\s*;/);
  assert.doesNotMatch(rule(".dock-flow"), /position:\s*fixed\s*;/);
  assert.match(rule(".dock-float"), /position:\s*fixed\s*;/);
  assert.match(dock, /screen === "play" \? "dock-float" : "dock-flow"/);
});

test("an open modal hides the dock instead of letting it peek out underneath", () => {
  assert.match(css, /\.main:has\(\.modal-backdrop\)\s*\.dock\s*\{[^}]*visibility:\s*hidden/);
});

test("modals stay inside the viewport and scroll their own body", () => {
  const modal = ui.match(/\.modal\s*\{([^}]*)\}/)?.[1] ?? "";
  const body = ui.match(/\.modal-body\s*\{([^}]*)\}/)?.[1] ?? "";
  assert.match(modal, /max-height:\s*calc\(100vh\s*-\s*32px\)/);
  assert.match(body, /overflow-y:\s*auto/);
  assert.match(body, /min-height:\s*0/);
});
