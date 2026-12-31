/* Launcher preference writes must not reject silently. Every settings control
 * calls patchSettings through `void`, so the store owns the error feedback and
 * tells the language picker whether it may change the live locale. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const store = source("src/state/store.tsx");
const screen = source("src/screens/Settings.tsx");
const ko = source("src/i18n/ko.ts");
const en = source("src/i18n/en.ts");

test("a failed settings write reports an error and keeps the live locale unchanged", () => {
  const start = store.indexOf("const patchSettings = useCallback(");
  const end = store.indexOf("const serversRef", start);
  assert.ok(start > 0 && end > start, "patchSettings block is missing or not delimited");
  const body = store.slice(start, end);

  assert.match(body, /try \{/);
  assert.match(body, /catch \{/);
  assert.match(body, /toast\("error", t\("settings\.saveError"\)\)/);
  assert.match(body, /return true;/);
  assert.match(body, /return false;/);
  assert.match(body, /\[toast, t\]/);

  assert.match(
    screen,
    /void patchSettings\(\{ language: v \}\)\.then\(\(saved\) => \{\s*if \(saved\) setLang\(v\);\s*\}\);/,
  );
  assert.doesNotMatch(
    screen,
    /void patchSettings\(\{ language: v \}\);\s*setLang\(v\);/,
    "the locale must not change before the write succeeds",
  );

  assert.match(ko, /saveError:\s*"설정을 저장하지 못했어요/);
  assert.match(en, /saveError:\s*"Couldn’t save the setting/);
});
