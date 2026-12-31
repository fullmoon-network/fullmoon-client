/* The saved-server list is just a file. A failed write must not leave the
 * dashboard showing a server that is not on disk, and the add form should
 * keep its draft so the user can retry. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const store = source("src/state/store.tsx");
const home = source("src/screens/Home.tsx");
const ko = source("src/i18n/ko.ts");
const en = source("src/i18n/en.ts");

test("server add/remove writes report errors and do not optimistically diverge", () => {
  const addStart = store.indexOf("const addServer = useCallback(");
  const removeStart = store.indexOf("const removeServer = useCallback(", addStart);
  const launchStart = store.indexOf("const launch = useCallback(", removeStart);
  assert.ok(addStart > 0 && removeStart > addStart && launchStart > removeStart);
  const add = store.slice(addStart, removeStart);
  const remove = store.slice(removeStart, launchStart);

  for (const body of [add, remove]) {
    assert.match(body, /try \{/);
    assert.match(body, /catch \{/);
    assert.match(body, /await core\.servers_save\(next\)/);
    assert.match(body, /toast\("error", t\("home\.serverSaveError"\)\)/);
    assert.doesNotMatch(body, /void core\.servers_save/);
    assert.ok(
      body.indexOf("await core.servers_save(next)") < body.indexOf("setServers(next)"),
      "the in-memory list must change only after the write succeeds",
    );
  }
  assert.match(add, /return true;/);
  assert.match(add, /return false;/);

  const formStart = home.indexOf('className="srv-add"');
  const submitStart = home.indexOf("onSubmit={(e) => {", formStart);
  const submitEnd = home.indexOf("</form>", submitStart);
  assert.ok(formStart > 0, "the server add form is missing");
  assert.ok(submitStart > 0 && submitEnd > submitStart);
  const submit = home.slice(submitStart, submitEnd);
  assert.match(submit, /if \(!draft\.address\.trim\(\) \|\| adding\) return;/);
  assert.match(submit, /setAdding\(true\)/);
  assert.match(submit, /\.then\(\(saved\) => \{/);
  assert.match(submit, /if \(saved\) setDraft\(\{ name: "", address: "" \}\);/);
  assert.match(submit, /\.finally\(\(\) => setAdding\(false\)\)/);
  assert.doesNotMatch(submit, /void addServer\([^;]+\);\s*\n\s*setDraft\(/);
  assert.match(home, /loading=\{adding\}\s+disabled=\{!draft\.address\.trim\(\) \|\| adding\}/);

  assert.match(ko, /serverSaveError:\s*"서버 목록을 저장하지 못했어요/);
  assert.match(en, /serverSaveError:\s*"Couldn’t save the server list/);
});
