import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const screens = {
  accounts: source("src/screens/Accounts.tsx"),
  home: source("src/screens/Home.tsx"),
  play: source("src/screens/Play.tsx"),
  topbar: source("src/components/TopBar.tsx"),
};
const ko = source("src/i18n/ko.ts");
const en = source("src/i18n/en.ts");

test("every user-visible external link reports a rejected open instead of dropping it", () => {
  for (const [name, body] of Object.entries(screens)) {
    assert.doesNotMatch(
      body,
      /void openExternal\([^;\n]*\)\s*;/,
      `${name} must not leave openExternal unhandled`,
    );
    assert.match(
      body,
      /void openExternal\([^)]*\)\.catch\(\(\) =>\s*toast\("error", t\("common\.linkError"\)\)/,
      `${name} must toast common.linkError when the browser cannot open`,
    );
  }
  assert.match(ko, /linkError:\s*"브라우저를 열지 못했어요/);
  assert.match(en, /linkError:\s*"Could not open your browser/);
});
