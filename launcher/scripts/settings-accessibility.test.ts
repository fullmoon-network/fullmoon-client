/* Settings selection controls: a visual `.active` class is not an accessible
 * state. These contracts pin the group labels, pressed states and swatch names
 * that let a screen reader say which option is currently chosen. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = (path: string) =>
  readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const ui = source("src/components/ui.tsx");
const settings = source("src/screens/Settings.tsx");
const hud = source("src/widgets/HudEditor.tsx");
const ko = source("src/i18n/ko.ts");
const en = source("src/i18n/en.ts");

test("Segmented exposes a labelled group and the pressed option", () => {
  const seg = ui.slice(ui.indexOf("export function Segmented"), ui.indexOf("/* ── Slider"));
  assert.ok(seg.length > 0, "Segmented is missing");
  assert.match(seg, /label\?: string;/);
  assert.match(seg, /role="group"/);
  assert.match(seg, /aria-label=\{label\}/);
  assert.match(seg, /type="button"/);
  assert.match(seg, /aria-pressed=\{o\.value === value\}/);
});

test("Settings nav and Java runtime cards announce the active item", () => {
  const nav = settings.slice(
    settings.indexOf('<nav className="set-nav"'),
    settings.indexOf("</nav>"),
  );
  assert.ok(nav.length > 0, "settings nav is missing");
  assert.match(nav, /aria-label=\{t\("nav\.settings"\)\}/);
  assert.match(nav, /type="button"/);
  assert.match(nav, /aria-pressed=\{tab === x\.id\}/);

  const java = settings.slice(
    settings.indexOf("{runtimes.map((j) => ("),
    settings.indexOf("runtimes.length === 0"),
  );
  assert.ok(java.length > 0, "Java runtime list is missing");
  assert.match(java, /type="button"/);
  assert.match(java, /aria-pressed=\{settings\?\.javaPath === j\.path\}/);
});

test("accent swatches have localized names and a pressed state", () => {
  const accents = settings.slice(
    settings.indexOf("{ACCENTS.map((a) => ("),
    settings.indexOf('<p className="set-hint">{t("settings.accentDesc")}'),
  );
  assert.ok(accents.length > 0, "accent swatches are missing");
  assert.match(accents, /type="button"/);
  assert.match(accents, /aria-label=\{t\(`settings\.accentNames\.\$\{a\.name\}`\)\}/);
  assert.match(accents, /aria-pressed=\{settings\.accent === a\.value\}/);
  for (const name of ["gold", "mint", "blue", "pink", "orange"]) {
    assert.match(ko, new RegExp(`${name}:\\s*"`), `ko accent name ${name}`);
    assert.match(en, new RegExp(`${name}:\\s*"`), `en accent name ${name}`);
  }
});

test("Settings and the HUD snap picker label their segmented groups", () => {
  assert.match(settings, /label=\{t\("settings\.theme"\)\}/);
  assert.match(settings, /label=\{t\("settings\.language"\)\}/);
  assert.match(hud, /label=\{t\("settings\.hudSnap"\)\}/);
});
