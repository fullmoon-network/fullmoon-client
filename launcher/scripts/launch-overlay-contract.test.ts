import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const store = source("src/state/store.tsx");
const ko = source("src/i18n/ko.ts");
const en = source("src/i18n/en.ts");

test("a failed force-quit reports the core rejection instead of dropping it", () => {
  const start = store.indexOf("const killGame = useCallback(");
  const end = store.indexOf("const clearLogs = useCallback(", start);
  assert.ok(start > 0 && end > start, "killGame block is missing or not delimited");
  const body = store.slice(start, end);
  assert.match(
    body,
    /try \{\s*await core\.game_kill\(game\.sessionId\);\s*toast\("info", t\("console\.killed"\)\);\s*\} catch \(e\) \{/,
    "the success toast must stay in the try block so a rejected kill cannot claim success",
  );
  assert.match(
    body,
    /toast\("error", t\("launchov\.killError", \{ reason: errText\(e\) \}\)\)/,
  );
  assert.match(ko, /killError:\s*"게임을 종료하지 못했어요/);
  assert.match(en, /killError:\s*"Couldn’t stop the game/);
});
