import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import { copyText } from "../src/core/clipboard.ts";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const accounts = source("src/screens/Accounts.tsx");
const store = source("src/state/store.tsx");
const bindings = source("src/core/bindings.ts");
const client = source("src/core/client.ts");
const mock = source("src/core/mockCore.ts");
const verify = source("scripts/verify.mjs");
const ko = source("src/i18n/ko.ts");
const en = source("src/i18n/en.ts");

test("a clean account screen offers one-click local testing", () => {
  assert.match(accounts, /LOCAL_TEST_USERNAME/);
  assert.match(accounts, /createLocalTestAccount/);
  assert.match(accounts, /accounts\.localTestAction/);
  assert.match(ko, /localTestAction:\s*"로컬 테스트 계정 만들기"/);
  assert.match(en, /localTestAction:\s*"Create local test account"/);
});

test("offline account creation follows the same core contract in browser and desktop", () => {
  assert.match(bindings, /auth_add_offline\(username: string\): Promise<Account>/);
  assert.doesNotMatch(bindings, /auth_add_offline\?\(/);
  assert.match(mock, /async auth_add_offline\(username: string\)/);
  assert.match(client, /return core\.auth_add_offline\(username\)/);
  assert.doesNotMatch(client, /if \(!\(core instanceof TauriCore\)\)/);
});

test("a failed account removal reports an error instead of dropping the rejection", () => {
  const start = store.indexOf("const removeAccount = useCallback(");
  assert.ok(start > 0, "removeAccount is missing");
  const end = store.indexOf("const refreshAccount", start);
  assert.ok(end > start, "removeAccount block is not delimited");
  const body = store.slice(start, end);
  assert.match(body, /try \{/);
  assert.match(body, /toast\("error", t\("accounts\.removeError"\)\)/);
  assert.match(ko, /removeError:\s*"계정을 제거하지 못했어요/);
  assert.match(en, /removeError:\s*"Couldn’t remove the account/);
});

test("a failed account switch reports an error instead of dropping the rejection", () => {
  const start = store.indexOf("const selectAccount = useCallback(");
  const end = store.indexOf("const removeAccount", start);
  assert.ok(start > 0 && end > start, "selectAccount block is missing or not delimited");
  const body = store.slice(start, end);
  assert.match(body, /try \{/);
  assert.match(body, /catch \{/);
  assert.match(body, /toast\("error", t\("accounts\.switchError"\)\)/);
  assert.match(
    body,
    /try \{\s*await core\.auth_select\(uuid\);\s*setActiveUuid\(uuid\);\s*\} catch \{/,
    "both the switch call and the active-account update must stay inside the try block",
  );
  assert.match(ko, /switchError:\s*"계정을 전환하지 못했어요/);
  assert.match(en, /switchError:\s*"Couldn’t switch accounts/);
});

test("the browser verification drives the clean-profile local account journey", () => {
  assert.match(verify, /accounts:\s*\[\]/);
  assert.match(verify, /activeUuid:\s*null/);
  assert.match(verify, /로컬 테스트 계정 만들기/);
  assert.match(verify, /FullmoonTest/);
  assert.match(verify, /09-offline-account/);
});

test("account copy actions report clipboard failure instead of claiming success", () => {
  const deviceStart = accounts.indexOf("function DeviceCodeModal(");
  const deviceEnd = accounts.indexOf("function AddAccountModal(", deviceStart);
  const heroStart = accounts.indexOf("function ActiveHero(");
  const heroEnd = accounts.indexOf("function AccountCard(", heroStart);
  assert.ok(
    deviceStart > 0 && deviceEnd > deviceStart && heroStart > 0 && heroEnd > heroStart,
    "account copy surfaces are missing or not delimited",
  );
  for (const [name, body] of [
    ["device code", accounts.slice(deviceStart, deviceEnd)],
    ["account uuid", accounts.slice(heroStart, heroEnd)],
  ] as const) {
    assert.doesNotMatch(
      body,
      /void navigator\.clipboard\?\.writeText/,
      `${name} must await the clipboard write before reporting success`,
    );
    assert.match(body, /await copyText\(/, `${name} must route through copyText`);
    assert.match(
      body,
      /toast\("error", t\("accounts\.copyError"\)\)/,
      `${name} must report a rejected clipboard write`,
    );
  }
  assert.match(ko, /copyError:\s*"복사하지 못했어요/);
  assert.match(en, /copyError:\s*"Couldn’t copy it/);
});

test("copyText distinguishes a completed clipboard write from a rejection", async () => {
  let written = "";
  assert.equal(
    await copyText("CODE-123", async (value) => {
      written = value;
    }),
    true,
  );
  assert.equal(written, "CODE-123");
  assert.equal(
    await copyText("CODE-123", async () => {
      throw new Error("clipboard denied");
    }),
    false,
  );
});

test("a failed account sync after device login closes with an error instead of freezing", () => {
  const start = accounts.indexOf("function DeviceCodeModal(");
  const end = accounts.indexOf("function AddAccountModal(", start);
  assert.ok(start > 0 && end > start, "DeviceCodeModal is missing or not delimited");
  const body = accounts.slice(start, end);
  assert.match(
    body,
    /else if \(status\.state === "done"\) \{[\s\S]*?try \{\s*await syncAccounts\(\);\s*\} catch \(e\) \{\s*if \(alive\.current\) fail\(e\);\s*return;\s*\}[\s\S]*?toast\("success", t\("accounts\.loggedIn"/,
    "device-login completion must not leave a rejected syncAccounts unhandled or show success before syncing",
  );
});
