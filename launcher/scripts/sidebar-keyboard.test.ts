/* The sidebar account summary opens the accounts screen. It must be a native
 * button so keyboard users get Enter and Space activation without a custom
 * key handler; a focusable div with role=button does not activate natively. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const sidebar = readFileSync(
  new URL("../src/components/Sidebar.tsx", import.meta.url),
  "utf8",
);

test("the sidebar account summary is a native keyboard-operable button", () => {
  const account =
    sidebar.split("\n").find((line) => line.includes('className="rail-account"')) ?? "";
  assert.ok(account.trimStart().startsWith("<button"), "sidebar account control must be a <button>");
  assert.match(account, /type="button"/);
  assert.match(account, /onClick=\{\(\) => go\("accounts"\)\}/);
  assert.match(sidebar, /const go = \(s: Screen\) => \{[\s\S]*?setScreen\(s\);/);
  assert.doesNotMatch(account, /role="button"/);
  assert.doesNotMatch(account, /tabIndex/);
});
