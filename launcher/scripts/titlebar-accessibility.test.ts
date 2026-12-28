/* The custom window chrome is visible in Korean and English. Its icon-only
 * controls must announce localized names instead of hard-coded English. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import en from "../src/i18n/en.ts";
import ko from "../src/i18n/ko.ts";

const titlebar = readFileSync(
  new URL("../src/components/TitleBar.tsx", import.meta.url),
  "utf8",
);

test("title bar window controls announce localized accessible names", () => {
  assert.doesNotMatch(titlebar, /aria-label="(?:minimize|maximize|restore|close)"/);
  assert.match(titlebar, /aria-label=\{t\("titlebar\.minimize"\)\}/);
  assert.match(
    titlebar,
    /aria-label=\{t\(maximized \? "titlebar\.restore" : "titlebar\.maximize"\)\}/,
  );
  assert.match(titlebar, /aria-label=\{t\("common\.close"\)\}/);

  assert.equal(ko.titlebar.minimize, "최소화");
  assert.equal(ko.titlebar.maximize, "최대화");
  assert.equal(ko.titlebar.restore, "이전 크기로 복원");
  assert.equal(en.titlebar.minimize, "Minimize");
  assert.equal(en.titlebar.maximize, "Maximize");
  assert.equal(en.titlebar.restore, "Restore");
});
