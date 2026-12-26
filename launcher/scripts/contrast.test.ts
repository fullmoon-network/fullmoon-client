import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const css = readFileSync(new URL("../src/styles/tokens.css", import.meta.url), "utf8");
const ui = readFileSync(new URL("../src/styles/ui.css", import.meta.url), "utf8");

const declaration = (source: string, name: string) => {
  const match = source.match(new RegExp(`${name}:\\s*([^;]+);`));
  assert.ok(match, `${name} is declared`);
  return match[1].trim();
};

const resolve = (value: string): string => {
  const alias = value.match(/^var\((--[^)]+)\)$/);
  return alias ? resolve(declaration(css, alias[1])) : value;
};

const rgb = (hex: string) => {
  const value = Number.parseInt(hex.slice(1), 16);
  return [(value >> 16) & 255, (value >> 8) & 255, value & 255] as const;
};

const luminance = (hex: string) => {
  const channels = rgb(hex).map((channel) => {
    const value = channel / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return channels[0] * 0.2126 + channels[1] * 0.7152 + channels[2] * 0.0722;
};

const contrast = (foreground: string, background: string) => {
  const values = [luminance(foreground), luminance(background)].sort((a, b) => b - a);
  return (values[0] + 0.05) / (values[1] + 0.05);
};

interface Theme {
  label: string;
  block: string;
}
const light: Theme = {
  label: "light",
  block: css.match(/:root\s*\{([\s\S]*?)\n\}/)?.[1] ?? "",
};
const dark: Theme = {
  label: "dark",
  block: css.match(/\[data-theme="dark"\]\s*\{([\s\S]*?)\n\}/)?.[1] ?? "",
};
for (const theme of [light, dark]) assert.ok(theme.block, `${theme.label} theme block exists`);

const declared = (theme: Theme, name: string) => {
  const pattern = new RegExp(`${name}:\\s*([^;]+);`);
  const own = theme.block.match(pattern);
  return (own ? own[1] : declaration(css, name)).trim();
};

const pair = (theme: Theme, fgName: string, bgName: string) => {
  const fg = resolve(declared(theme, fgName));
  const bg = resolve(declared(theme, bgName));
  assert.match(fg, /^#[0-9a-f]{6}$/i, `${theme.label} ${fgName} resolves to a hex colour`);
  assert.match(bg, /^#[0-9a-f]{6}$/i, `${theme.label} ${bgName} resolves to a hex colour`);
  return { fg, bg, ratio: contrast(fg, bg) };
};

const clears = (theme: Theme, fg: string, bg: string, floor = 4.5) => {
  const { fg: f, bg: b, ratio } = pair(theme, fg, bg);
  assert.ok(ratio >= floor, `${theme.label} ${fg} (${f}) on ${bg} (${b}) clears ${floor}:1 — got ${ratio.toFixed(2)}`);
};

test("tertiary text clears the small-text contrast floor in both themes", () => {
  for (const theme of [light, dark]) {
    for (const surface of ["--bg", "--surface", "--sunken"]) {
      clears(theme, "--text-3", surface);
    }
  }
});

test("status badges clear 4.5:1 on their soft tint", () => {
  for (const theme of [light, dark]) {
    clears(theme, "--success", "--success-soft");
    clears(theme, "--warning", "--warning-soft");
    clears(theme, "--danger", "--danger-soft");
    clears(theme, "--info", "--info-soft");
  }
});

test("accent and danger fills keep their ink legible on hover", () => {
  for (const theme of [light, dark]) {
    clears(theme, "--on-accent", "--accent-fill");
    clears(theme, "--on-accent", "--accent-fill-hover");
    clears(theme, "--fill-ink", "--danger-fill");
    clears(theme, "--fill-ink", "--danger-fill-hover");
  }
});

test("buttons and the dock warn state use the legible hover/fill ink", () => {
  assert.match(ui, /\.btn-primary:hover\s*\{[^}]*background:\s*var\(--accent-fill-hover\)/);
  const shell = readFileSync(new URL("../src/styles/shell.css", import.meta.url), "utf8");
  assert.match(shell, /\.playbtn-warn\s*\{[^}]*color:\s*var\(--fill-ink\)/);
  assert.match(shell, /\.playbtn-warn:hover\s*\{[^}]*background:\s*var\(--danger-fill-hover\)/);
});

test("the runtime accent hover stays lighter than the fill in the light theme", () => {
  const store = readFileSync(new URL("../src/state/store.tsx", import.meta.url), "utf8");
  const match = store.match(/--accent-fill-hover",\s*relight\(hex,\s*dark\s*\?\s*([\d.]+)\s*:\s*([\d.]+)\)/);
  assert.ok(match, "the store derives --accent-fill-hover from the accent");
  assert.ok(Number(match![1]) >= 0.4, "dark hover keeps a legible gold");
  assert.ok(Number(match![2]) >= 0.6, "light hover stays lighter than the fill so dark ink keeps contrast");
});
