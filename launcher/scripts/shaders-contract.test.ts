import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const mods = source("src/screens/Mods.tsx");
const bindings = source("src/core/bindings.ts");
const client = source("src/core/tauriCore.ts");
const mock = source("src/core/mockCore.ts");
const ko = source("src/i18n/ko.ts");
const en = source("src/i18n/en.ts");

test("the mods screen offers one-click shader install", () => {
  assert.match(mods, /shaders_install/);
  assert.match(mods, /mods\.shaderInstall/);
  assert.match(ko, /shaderInstall:\s*"쉐이더 설치"/);
  assert.match(en, /shaderInstall:\s*"Install shaders"/);
});

test("mod toggle and favorite writes roll back and report when the core rejects", () => {
  const toggleStart = mods.indexOf("const toggle = async");
  const starStart = mods.indexOf("const star = async");
  assert.ok(toggleStart > 0 && starStart > toggleStart, "mod write handlers are missing");
  const toggle = mods.slice(toggleStart, starStart);
  const starEnd = mods.indexOf("\n  const vanilla", starStart);
  assert.ok(starEnd > starStart, "star handler is not delimited");
  const star = mods.slice(starStart, starEnd);
  for (const body of [toggle, star]) {
    assert.match(body, /try \{/);
    assert.match(body, /catch \{/);
    assert.match(body, /toast\("error", t\("mods\.saveError"\)\)/);
  }
  assert.match(toggle, /enabled: !enabled/);
  assert.match(star, /favorite: !favorite/);
  assert.match(ko, /saveError:\s*"모드 설정을 저장하지 못했어요/);
  assert.match(en, /saveError:\s*"Couldn’t save the mod setting/);
});

test("a failed shader status read offers a retry instead of an endless loading button", () => {
  const start = mods.indexOf("function ShaderEasy(");
  const end = mods.indexOf("export function ModsScreen", start);
  assert.ok(start > 0 && end > start, "ShaderEasy block is missing or not delimited");
  const body = mods.slice(start, end);
  assert.match(body, /const \[loadFailed, setLoadFailed\] = useState\(false\)/);
  assert.match(body, /setLoadFailed\(true\)/);
  assert.match(body, /setAttempt\(\(n\) => n \+ 1\)/);
  assert.match(body, /t\("mods\.shaderRetry"\)/);
  assert.match(body, /\[attempt, instanceId, toast\]/);
  assert.match(ko, /shaderRetry:\s*"셰이더 상태 다시 확인"/);
  assert.match(en, /shaderRetry:\s*"Retry shader check"/);
});

test("shader commands exist on the core contract in browser and desktop", () => {
  assert.match(bindings, /shaders_install\(instanceId: string\): Promise<ShaderStatus>/);
  assert.match(client, /shaders_install = \(instanceId: string\)/);
  assert.match(mock, /async shaders_install\(instanceId: string\)/);
});

test("a failed mod list read clears stale cards and offers a retry", () => {
  const start = mods.indexOf("export function ModsScreen(");
  assert.ok(start > 0, "ModsScreen is missing");
  const body = mods.slice(start);
  assert.match(body, /const \[loadFailed, setLoadFailed\] = useState\(false\)/);
  assert.match(body, /const \[attempt, setAttempt\] = useState\(0\)/);
  assert.match(body, /setMods\(\[\]\)/);
  assert.match(body, /setLoadFailed\(true\)/);
  assert.match(body, /setAttempt\(\(n\) => n \+ 1\)/);
  assert.match(body, /\[attempt, selectedInstanceId, shaderTick, t, toast\]/);
  assert.match(body, /toast\("error", t\("mods\.loadError"\)\)/);
  assert.match(body, /t\("mods\.reload"\)/);
  assert.match(ko, /loadError:\s*"모드 목록을 불러오지 못했어요/);
  assert.match(en, /loadError:\s*"Couldn’t load the mod list/);
});
