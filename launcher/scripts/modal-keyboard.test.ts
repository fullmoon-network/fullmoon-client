/* The Modal dialog's keyboard contract: it takes focus, keeps Tab inside,
   closes on Escape, returns focus to what opened it, and names itself for
   assistive tech. The rendered behaviour is measured by the modal-focus
   harness; this pins the source so a refactor cannot silently drop it. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import ko from "../src/i18n/ko.ts";
import en from "../src/i18n/en.ts";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const ui = source("src/components/ui.tsx");
const modal = ui.slice(
  ui.indexOf("export function Modal("),
  ui.indexOf("/* ── ConfirmModal"),
);

test("the modal dialog is named and can hold focus itself", () => {
  assert.match(modal, /role="dialog"/);
  assert.match(modal, /aria-modal="true"/);
  assert.match(modal, /aria-labelledby=\{titleId\}/);
  assert.match(modal, /<h2 id=\{titleId\}>\{title\}<\/h2>/);
  assert.match(modal, /tabIndex=\{-1\}/);
  assert.match(modal, /dialog\?\.focus\(\)/);
});

test("Tab stays inside the modal and Escape closes it", () => {
  assert.match(modal, /e\.key === "Escape"/);
  assert.match(modal, /e\.key !== "Tab"/);
  assert.match(modal, /e\.shiftKey && active === first/);
  assert.match(modal, /!e\.shiftKey && active === last/);
  assert.match(modal, /if \(!dialog\?\.contains\(active\)\)/);
});

test("Shift+Tab from the dialog itself enters the last control, not the page", () => {
  assert.match(
    modal,
    /if \(active === dialog\) \{\n\s+e\.preventDefault\(\);\n\s+\(e\.shiftKey \? last : first\)\.focus\(\);\n\s+return;\n\s+\}/,
  );
  const selfGuard = modal.indexOf("if (active === dialog)");
  const outsideGuard = modal.indexOf("if (!dialog?.contains(active))");
  assert.ok(
    selfGuard > 0 && selfGuard < outsideGuard,
    "the dialog-itself guard must run before the outside-dialog fallback",
  );
});

test("a content swap inside an open modal pulls focus back in", () => {
  assert.match(
    modal,
    /if \(dialog && !dialog\.contains\(document\.activeElement\)\) dialog\.focus\(\)/,
  );
});

test("closing the modal returns focus to the control that opened it", () => {
  assert.match(modal, /document\.activeElement instanceof HTMLElement/);
  assert.match(
    modal,
    /if \(restore\.current\?\.isConnected\) restore\.current\.focus\(\)/,
  );
});

test("the close button label is localised, not hard-coded English", () => {
  assert.match(modal, /label=\{t\("common\.close"\)\}/);
  assert.doesNotMatch(modal, /label="close"/);
  assert.equal(ko.common.close, "닫기");
  assert.equal(en.common.close, "Close");
});

test("Escape and Tab during IME composition are left to the IME", () => {
  assert.match(ui, /import \{ composing \} from "\.\.\/core\/keys"/);
  const guard = modal.indexOf("if (composing(e)) return;");
  assert.ok(guard > 0, "the modal key handler needs the IME guard");
  assert.ok(
    guard < modal.indexOf('e.key === "Escape"'),
    "the IME guard must run before Escape closes the dialog",
  );
  assert.ok(
    guard < modal.indexOf('e.key !== "Tab"'),
    "the IME guard must run before Tab moves focus",
  );
});
