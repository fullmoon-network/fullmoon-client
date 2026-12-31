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
  const navStart = settings.indexOf('className="set-nav"');
  const nav = settings.slice(navStart, settings.indexOf("</GlideList>", navStart));
  assert.ok(navStart > 0 && nav.length > 0, "settings nav is missing");
  assert.match(nav, /role="navigation"/);
  assert.match(nav, /label=\{t\("nav\.settings"\)\}/);
  assert.match(nav, /aria-current=\{tab === x\.id \? "page" : undefined\}/);
  assert.match(nav, /data-current=\{tab === x\.id \? "true" : undefined\}/);

  const java = settings.slice(
    settings.indexOf("{runtimes.map((j) => {"),
    settings.indexOf("runtimes.length === 0"),
  );
  assert.ok(java.length > 0, "Java runtime list is missing");
  assert.match(settings, /role="radiogroup" aria-label=\{t\("settings\.javaRuntime"\)\}/);
  assert.match(java, /<button[\s\S]*?role="radio"/);
  assert.match(java, /aria-checked=\{chosen\}/);
  assert.match(java, /const chosen = settings\?\.javaPath === j\.path;/);
});

test("accent swatches have localized names and a pressed state", () => {
  const accents = settings.slice(
    settings.indexOf("{ACCENT_METALS.map((m) => ("),
    settings.indexOf('<p className="set-hint">{t("settings.accentDesc")}'),
  );
  assert.ok(accents.length > 0, "accent swatches are missing");
  assert.match(settings, /role="radiogroup" aria-label=\{t\("settings\.accent"\)\}/);
  assert.match(accents, /role="radio"/);
  assert.match(accents, /aria-checked=\{metal === m\}/);
  assert.match(accents, /t\(`settings\.metal\.\$\{m\}`\)/);
  assert.match(settings, /const metal = accentMetal\(settings\.accent\);/);
  for (const name of ["gilt", "silver", "bronze"]) {
    assert.match(ko, new RegExp(`${name}:\\s*"`), `ko accent name ${name}`);
    assert.match(en, new RegExp(`${name}:\\s*"`), `en accent name ${name}`);
  }
});

test("Settings and the HUD snap picker label their segmented groups", () => {
  assert.match(settings, /label=\{t\("settings\.theme"\)\}/);
  assert.match(settings, /label=\{t\("settings\.language"\)\}/);
  assert.match(hud, /label=\{t\("settings\.hudSnap"\)\}/);
});
