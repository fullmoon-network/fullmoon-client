/* The dock's upward account menu must be dismissible from the keyboard.
 * TopMenu already closes on Escape; DockMenu only installed a mouse outside
 * listener, so keyboard users could open it and then had no Escape exit. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const playDock = source("src/components/PlayDock.tsx");
const topbar = source("src/components/TopBar.tsx");

test("the dock menu closes on Escape and tears down both document listeners", () => {
  const start = playDock.indexOf("function DockMenu(");
  const end = playDock.indexOf("export function PlayDock", start);
  assert.ok(start > 0 && end > start, "DockMenu block is missing or not delimited");
  const body = playDock.slice(start, end);

  assert.match(body, /e\.key === "Escape"/);
  assert.match(body, /document\.addEventListener\("mousedown", onDown\)/);
  assert.match(body, /document\.addEventListener\("keydown", onKey\)/);
  assert.match(body, /document\.removeEventListener\("mousedown", onDown\)/);
  assert.match(body, /document\.removeEventListener\("keydown", onKey\)/);
  assert.match(topbar, /e\.key === "Escape"/, "TopMenu remains the parity reference");
});
