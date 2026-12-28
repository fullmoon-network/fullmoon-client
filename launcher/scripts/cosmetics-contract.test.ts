/* Cosmetic equip/unequip writes are user-visible state. A rejected write must
 * not leave the UI claiming a change, and success feedback must wait for the
 * core to finish writing and re-reading the loadout. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const store = source("src/state/store.tsx");
const screen = source("src/screens/Cosmetics.tsx");
const ko = source("src/i18n/ko.ts");
const en = source("src/i18n/en.ts");

test("cosmetic equip failures report an error and only toast success after the write", () => {
  const start = store.indexOf("const equip = useCallback(");
  const end = store.indexOf("const activeAccount", start);
  assert.ok(start > 0 && end > start, "equip callback is missing or not delimited");
  const body = store.slice(start, end);

  assert.match(body, /try \{/);
  assert.match(body, /catch \{/);
  assert.match(body, /await core\.cosmetics_equip\(activeUuid, slot, itemId\)/);
  assert.match(body, /setLoadout\(await core\.cosmetics_equipped\(activeUuid\)\)/);
  assert.match(body, /toast\("error", t\("cosmetics\.saveError"\)\)/);
  assert.ok(
    body.indexOf("await core.cosmetics_equip") <
      body.indexOf('toast("success", t("cosmetics.equippedToast"'),
    "equipped toast must wait until the write succeeds",
  );
  assert.ok(
    body.indexOf("await core.cosmetics_equip") <
      body.indexOf('toast("info", t("cosmetics.unequippedToast"'),
    "unequipped toast must wait until the write succeeds",
  );
  assert.match(body, /\[activeUuid, cosmetics, loadout, toast, t\]/);

  const equipItemStart = screen.indexOf("const equipItem");
  const equipItemEnd = screen.indexOf("if (!activeAccount)", equipItemStart);
  assert.ok(equipItemStart > 0 && equipItemEnd > equipItemStart);
  const equipItem = screen.slice(equipItemStart, equipItemEnd);
  assert.match(equipItem, /void equip\(item\.slot, isEquipped \? null : item\.id\)/);
  assert.doesNotMatch(
    equipItem,
    /toast\("info", t\("cosmetics\.unequippedToast"/,
    "the screen must not announce an unequip before the write resolves",
  );

  assert.match(ko, /saveError:\s*"코스메틱 설정을 저장하지 못했어요/);
  assert.match(en, /saveError:\s*"Couldn’t save the cosmetic setting/);
});
