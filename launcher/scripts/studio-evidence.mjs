/* Fullmoon Clip Studio — headless Chromium evidence harness.
 *
 * Captures the dark/light x ko/en matrix + dialogs, audits computed WCAG AA
 * contrast for every visible text node on a solid surface, and benchmarks the
 * 64-track / 256-clip stress timeline (idle / scroll / play / zoom edit).
 *
 * Usage:
 *   STUDIO_CHROME=/path/to/chrome node scripts/studio-evidence.mjs
 *   STUDIO_URL=http://127.0.0.1:5921 STUDIO_EVIDENCE=/path/to/evidence node ...
 */
import puppeteer from "puppeteer-core";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const CHROME = process.env.STUDIO_CHROME;
const BASE_URL = process.env.STUDIO_URL || "http://127.0.0.1:5921";
const EVIDENCE = process.env.STUDIO_EVIDENCE || "/mnt/ssd120/evidence/fullmoon-studio";
const SHOTS = join(EVIDENCE, "screenshots");
const BENCH = join(EVIDENCE, "bench");
const VIEWPORT = { width: 1600, height: 1000, deviceScaleFactor: 1 };

if (!CHROME) {
  console.error("STUDIO_CHROME must point at a Chrome/Chromium executable");
  process.exit(2);
}
mkdirSync(SHOTS, { recursive: true });
mkdirSync(BENCH, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const summary = { startedAt: new Date().toISOString(), baseUrl: BASE_URL, chrome: CHROME, viewport: VIEWPORT, screenshots: [], contrast: [], benchmark: null, errors: [] };

async function waitFrames(page, n = 3) {
  await page.evaluate(
    (count) =>
      new Promise((resolve) => {
        let i = 0;
        const tick = () => (++i >= count ? resolve() : requestAnimationFrame(tick));
        requestAnimationFrame(tick);
      }),
    n,
  );
}

async function applyPrefs(page, { theme, language }) {
  await page.evaluate(
    ({ theme, language }) => {
      const key = "pinion.v1.state";
      let state = {};
      try {
        state = JSON.parse(localStorage.getItem(key) || "{}");
      } catch {
        state = {};
      }
      state.settings = { ...(state.settings || {}), theme, language };
      localStorage.setItem(key, JSON.stringify(state));
      localStorage.removeItem("pinion.studio.recovery.v1");
      localStorage.removeItem("pinion.studio.projects.v1");
    },
    { theme, language },
  );
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.waitForSelector("[data-studio-root]", { timeout: 20000 });
  await waitFrames(page, 8);
  await sleep(120);
}

async function shot(page, name) {
  const path = join(SHOTS, `${name}.png`);
  await page.screenshot({ path, type: "png" });
  summary.screenshots.push({ name, path, theme: await page.evaluate(() => document.documentElement.dataset.theme || "dark") });
  return path;
}

async function clickAspect(page, index) {
  // first .studio-segmented group in the top bar is the 16:9 / 9:16 switch
  await page.evaluate((idx) => {
    const group = document.querySelector(".studio-top-actions .studio-segmented");
    const buttons = group ? [...group.querySelectorAll("button")] : [];
    buttons[idx]?.click();
  }, index);
  await waitFrames(page, 10);
  await sleep(150);
}

async function openDialog(page, selector) {
  await page.click(selector);
  await page.waitForSelector(".studio-dialog", { visible: true, timeout: 8000 });
  await waitFrames(page, 6);
  await sleep(120);
}

async function closeDialog(page) {
  await page.evaluate(() => {
    const btn = document.querySelector(".studio-dialog-close");
    if (btn) btn.click();
  });
  await sleep(120);
}

async function selectFirstClip(page) {
  const ok = await page.evaluate(() => {
    const el = document.querySelector("[data-studio-clip]");
    if (!el) return false;
    el.focus();
    el.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    return true;
  });
  await waitFrames(page, 6);
  await sleep(160);
  return ok;
}

/* ───────────────────────── WCAG AA contrast audit ───────────────────────── */

const CONTRAST_AUDIT = () => {
  const parse = (raw) => {
    if (!raw) return null;
    const s = raw.trim().toLowerCase();
    if (s === "transparent") return [0, 0, 0, 0];
    let m = s.match(/^rgba?\(([^)]+)\)$/);
    if (m) {
      const p = m[1].split(/[,\s/]+/).filter(Boolean).map(Number);
      return [p[0], p[1], p[2], p.length > 3 ? p[3] : 1];
    }
    m = s.match(/^color\(srgb\s+([^)]+)\)$/);
    if (m) {
      const p = m[1].split(/[\s/]+/).filter(Boolean).map(Number);
      return [p[0] * 255, p[1] * 255, p[2] * 255, p.length > 3 ? p[3] : 1];
    }
    m = s.match(/^#([0-9a-f]{6})$/i);
    if (m) {
      const v = parseInt(m[1], 16);
      return [(v >> 16) & 255, (v >> 8) & 255, v & 255, 1];
    }
    m = s.match(/^#([0-9a-f]{3})$/i);
    if (m) {
      const v = m[1].split("").map((c) => parseInt(c + c, 16));
      return [v[0], v[1], v[2], 1];
    }
    return null;
  };
  const over = (fg, bg) => {
    const a = fg[3] ?? 1;
    return [fg[0] * a + bg[0] * (1 - a), fg[1] * a + bg[1] * (1 - a), fg[2] * a + bg[2] * (1 - a), 1];
  };
  const lum = (c) => {
    const v = c.slice(0, 3).map((x) => {
      const n = Math.max(0, Math.min(255, x)) / 255;
      return n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
  };
  const ratio = (a, b) => {
    const l1 = lum(a);
    const l2 = lum(b);
    return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
  };
  const visible = (el) => {
    const cs = getComputedStyle(el);
    if (cs.display === "none" || cs.visibility === "hidden") return false;
    const r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) return false;
    if (r.bottom < 0 || r.right < 0 || r.top > innerHeight || r.left > innerWidth) return false;
    return true;
  };
  const label = (el) => {
    const id = el.id ? `#${el.id}` : "";
    const cls = typeof el.className === "string" && el.className ? `.${el.className.trim().split(/\s+/).slice(0, 2).join(".")}` : "";
    return `${el.tagName.toLowerCase()}${id}${cls}`;
  };

  const checked = [];
  const violations = [];
  const skipped = { hidden: 0, unparsed: 0, noBackground: 0 };
  let gradientBackgrounds = 0;
  let minRatio = Infinity;
  const seen = new Set();

  const elements = document.querySelectorAll(".studio-shell *");
  for (const el of elements) {
    const ownText = [...el.childNodes]
      .filter((n) => n.nodeType === 3)
      .map((n) => n.textContent.trim())
      .join(" ")
      .trim();
    if (!ownText) continue;
    if (el.closest("[aria-hidden='true']")) { skipped.hidden++; continue; }
    if (el.disabled || el.closest("[disabled]")) { skipped.hidden++; continue; }
    if (!visible(el)) { skipped.hidden++; continue; }

    const cs = getComputedStyle(el);
    const fgRaw = parse(cs.color);
    if (!fgRaw) { skipped.unparsed++; continue; }

    // Effective opacity up to .studio-shell, and the painted background chain
    // at the element's centre point. An ancestor only contributes if its box
    // covers that point (so a 1px ruler tick cannot hide the ruler behind it),
    // and translucent surfaces are composited over their real parent surface.
    const rect = el.getBoundingClientRect();
    const cx = rect.left + rect.width / 2;
    const cy = rect.top + rect.height / 2;
    let opacity = 1;
    const layers = [];
    let overGradient = false;
    let node = el;
    while (node && node !== document.documentElement) {
      const s = getComputedStyle(node);
      opacity *= Number.parseFloat(s.opacity || "1");
      if (s.backgroundImage && s.backgroundImage !== "none") overGradient = true;
      const c = parse(s.backgroundColor);
      if (c && c[3] > 0.001) {
        const r = node.getBoundingClientRect();
        const covers = cx >= r.left - 1 && cx <= r.right + 1 && cy >= r.top - 1 && cy <= r.bottom + 1;
        if (covers) {
          layers.push(c);
          if (c[3] >= 0.999) break;
        }
      }
      node = node.parentElement;
    }
    if (!layers.length) { skipped.noBackground++; continue; }
    if (overGradient) gradientBackgrounds++;
    // composite outermost -> innermost; if nothing opaque was found, assume page white
    let bg = layers[layers.length - 1];
    bg = bg[3] >= 0.999 ? [bg[0], bg[1], bg[2], 1] : over(bg, [255, 255, 255, 1]);
    for (let i = layers.length - 2; i >= 0; i--) bg = over(layers[i], bg);
    const fg = over([fgRaw[0], fgRaw[1], fgRaw[2], (fgRaw[3] ?? 1) * opacity], bg);
    const r = ratio(fg, bg);
    const fontSize = Number.parseFloat(cs.fontSize) || 12;
    const bold = Number.parseInt(cs.fontWeight, 10) >= 700;
    const large = fontSize >= 24 || (bold && fontSize >= 18.66);
    const required = large ? 3 : 4.5;
    minRatio = Math.min(minRatio, r);
    const entry = {
      selector: label(el),
      text: ownText.slice(0, 48),
      color: cs.color,
      background: `rgb(${Math.round(bg[0])}, ${Math.round(bg[1])}, ${Math.round(bg[2])})`,
      fontSize,
      bold,
      ratio: Math.round(r * 100) / 100,
      required,
    };
    const key = `${entry.selector}|${entry.color}|${entry.background}|${entry.ratio}`;
    if (!seen.has(key)) {
      seen.add(key);
      checked.push(entry);
    }
    if (r < required) violations.push(entry);
  }
  return {
    checked: checked.length,
    violations: violations.slice(0, 40),
    violationCount: violations.length,
    minRatio: Number.isFinite(minRatio) ? Math.round(minRatio * 100) / 100 : null,
    skipped,
    gradientBackgrounds,
    sampled: checked.slice(0, 8),
  };
};

async function contrastAudit(page, tag) {
  const result = await page.evaluate(CONTRAST_AUDIT);
  const record = { tag, ...result };
  summary.contrast.push(record);
  return record;
}

/* ───────────────────────── 64-track benchmark ───────────────────────── */

async function domSnapshot(page) {
  return page.evaluate(() => {
    const rows = document.querySelectorAll("[data-studio-track-row]");
    const clips = document.querySelectorAll("[data-studio-clip]");
    const chip = document.querySelector("[data-studio-virtualized-count]");
    return {
      trackRowsRendered: rows.length,
      clipsRendered: clips.length,
      totalDomNodes: document.querySelectorAll("*").length,
      virtualizedText: chip ? chip.textContent.trim() : null,
      statusStrip: document.querySelector(".studio-status-strip")?.textContent.trim() ?? null,
    };
  });
}

async function measureRaf(page, durationMs, driverName) {
  return page.evaluate(
    async ({ durationMs, driverName }) => {
      const deltas = [];
      let stop = false;
      let frameNo = 0;
      const scroll = document.querySelector("[data-studio-timeline-scroll]");
      const zoom = document.querySelector(".studio-zoom-control input[type=range]");
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
      let maxScroll = scroll ? scroll.scrollHeight - scroll.clientHeight : 0;

      // Warm up one frame, then start sampling.
      await new Promise((r) => requestAnimationFrame(r));
      let last = performance.now();
      const start = last;

      await new Promise((resolve) => {
        const tick = (now) => {
          if (stop) return resolve();
          if (last > 0) deltas.push(now - last);
          last = now;
          frameNo++;
          if (driverName === "scroll" && scroll) {
            maxScroll = scroll.scrollHeight - scroll.clientHeight;
            const next = scroll.scrollTop + 140;
            scroll.scrollTop = next > maxScroll ? 0 : next;
          }
          if (driverName === "zoom" && zoom && frameNo % 4 === 0) {
            const next = 28 + ((frameNo * 7) % 96);
            setter.call(zoom, String(next));
            zoom.dispatchEvent(new Event("input", { bubbles: true }));
          }
          if (now - start >= durationMs) {
            stop = true;
            resolve();
          } else {
            requestAnimationFrame(tick);
          }
        };
        requestAnimationFrame(tick);
      });

      const sorted = [...deltas].sort((a, b) => a - b);
      const at = (p) => sorted[Math.min(sorted.length - 1, Math.floor(p * (sorted.length - 1)))] ?? 0;
      const mean = sorted.reduce((a, b) => a + b, 0) / Math.max(1, sorted.length);
      return {
        frames: sorted.length,
        meanMs: +mean.toFixed(2),
        fps: +(1000 / Math.max(0.001, mean)).toFixed(1),
        p50Ms: +at(0.5).toFixed(2),
        p95Ms: +at(0.95).toFixed(2),
        p99Ms: +at(0.99).toFixed(2),
        maxMs: +(sorted[sorted.length - 1] ?? 0).toFixed(2),
        over33ms: sorted.filter((n) => n > 33.34).length,
        over50ms: sorted.filter((n) => n > 50).length,
      };
    },
    { durationMs, driverName },
  );
}

async function actionLatency(page, selector) {
  return page.evaluate(async (sel) => {
    const el = document.querySelector(sel);
    if (!el) return null;
    const t0 = performance.now();
    el.click();
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    await new Promise((r) => setTimeout(r, 0));
    return +(performance.now() - t0).toFixed(2);
  }, selector);
}

async function runBenchmark(page) {
  const dom = await domSnapshot(page);
  const settled = await measureRaf(page, 1500, "idle");
  const scroll = await measureRaf(page, 2500, "scroll");
  // reset scroll and zoom
  await page.evaluate(() => {
    const s = document.querySelector("[data-studio-timeline-scroll]");
    if (s) s.scrollTop = 0;
  });
  await waitFrames(page, 4);
  // play for 2.5s (drives the transport rAF loop + live playhead)
  const parseTimecode = (text) => {
    const m = /^(\d+):(\d+(?:\.\d+)?)$/.exec(text || "");
    return m ? Number(m[1]) * 60 + Number(m[2]) : NaN;
  };
  const playBefore = parseTimecode(await page.evaluate(() => document.querySelector(".studio-timecode strong")?.textContent));
  const ariaBefore = await page.evaluate(() => document.querySelector("[data-studio-play]")?.getAttribute("aria-label") || "");
  await page.evaluate(() => document.querySelector("[data-studio-play]")?.click());
  await sleep(250);
  const play = await measureRaf(page, 2500, "play");
  const playState = await page.evaluate(() => ({
    time: document.querySelector(".studio-timecode strong")?.textContent || "",
    pill: document.querySelector(".studio-shuttle-pill")?.textContent || "",
    transport: document.querySelector("[data-studio-play]")?.getAttribute("aria-label") || "",
    corner: document.querySelector(".studio-stage-corner-br")?.textContent || "",
    line: document.querySelector(".studio-playhead-line")?.getAttribute("style") || "",
  }));
  await page.evaluate(() => document.querySelector("[data-studio-play]")?.click());
  await sleep(150);
  const playAfter = parseTimecode(playState.time);
  play.playback = {
    advancedSec: +(playAfter - playBefore).toFixed(2),
    timecodeBefore: playState.time,
    ariaBefore,
    transportDuring: playState.transport,
    pillDuring: playState.pill,
    cornerDuring: playState.corner,
    playheadLeft: playState.line,
  };
  if (!(play.playback.advancedSec >= 1.5)) {
    summary.errors.push(`playback did not advance: ${JSON.stringify(play.playback)}`);
  }
  if (play.playback.transportDuring === ariaBefore) {
    summary.errors.push("transport button did not switch to pause while playing");
  }
  // continuous zoom edits (worst-case timeline re-render)
  const zoom = await measureRaf(page, 2500, "zoom");
  // single-action paint latencies
  const latencies = {
    lowSpecToggle: await actionLatency(page, ".studio-low-spec"),
    addTrack: await actionLatency(page, "[data-studio-add-track]"),
  };
  // restore low-spec after the toggle measurement
  await page.evaluate(() => {
    const el = document.querySelector(".studio-low-spec");
    if (el && el.getAttribute("aria-pressed") !== "true") el.click();
  });
  const memory = await page.evaluate(() => (performance.memory ? {
    usedJSHeapMB: +(performance.memory.usedJSHeapSize / 1048576).toFixed(1),
    totalJSHeapMB: +(performance.memory.totalJSHeapSize / 1048576).toFixed(1),
  } : null));
  const ua = await page.evaluate(() => navigator.userAgent);
  return { userAgent: ua, dom, settled, scroll, play, zoom, actionLatencyMs: latencies, memory };
}

/* ───────────────────────── main ───────────────────────── */

const browser = await puppeteer.launch({
  executablePath: CHROME,
  headless: "new",
  args: [
    "--no-sandbox",
    "--disable-dev-shm-usage",
    "--enable-precise-memory-info",
    "--force-device-scale-factor=1",
    "--font-render-hinting=none",
  ],
  defaultViewport: VIEWPORT,
});

try {
  const page = await browser.newPage();
  page.on("pageerror", (err) => summary.errors.push(`pageerror: ${err.message}`));
  page.on("console", (msg) => {
    if (msg.type() === "error") summary.errors.push(`console: ${msg.text()}`);
  });

  const url = `${BASE_URL}/?studio=stress`;
  await page.goto(url, { waitUntil: "domcontentloaded" });
  await page.waitForSelector("[data-studio-root]", { timeout: 20000 });
  await waitFrames(page, 8);

  // 1) main matrix
  for (const [theme, language] of [["dark", "ko"], ["light", "ko"], ["dark", "en"], ["light", "en"]]) {
    await applyPrefs(page, { theme, language });
    await shot(page, `studio-${theme}-${language}-16x9`);
    await contrastAudit(page, `${theme}-${language}-16x9`);
  }

  // 2) 9:16 shorts layout + blurred background preset
  await applyPrefs(page, { theme: "dark", language: "ko" });
  await clickAspect(page, 1);
  await shot(page, "studio-dark-ko-9x16");
  await contrastAudit(page, "dark-ko-9x16");
  await applyPrefs(page, { theme: "light", language: "en" });
  await clickAspect(page, 1);
  await shot(page, "studio-light-en-9x16");

  // 3) selected clip -> inspector
  await applyPrefs(page, { theme: "dark", language: "ko" });
  const selected = await selectFirstClip(page);
  if (selected) {
    await shot(page, "studio-dark-ko-clip-selected");
    await contrastAudit(page, "dark-ko-clip-selected");
  }

  // 4) export dialog (dark/ko) + discord 2-pass preset
  await openDialog(page, "[data-studio-export]");
  await shot(page, "studio-dark-ko-export-dialog");
  const exportAudit = await contrastAudit(page, "dark-ko-export-dialog");
  await page.evaluate(() => {
    const buttons = [...document.querySelectorAll(".studio-export-preset")];
    const discord = buttons.find((b) => /Discord|디스코드/i.test(b.textContent || "") && /8/.test(b.textContent || ""));
    discord?.click();
  });
  await sleep(120);
  await shot(page, "studio-dark-ko-export-discord8");
  await closeDialog(page);

  // 5) projects dialog (light/en)
  await applyPrefs(page, { theme: "light", language: "en" });
  await openDialog(page, "[data-studio-projects]");
  await shot(page, "studio-light-en-projects-dialog");
  await contrastAudit(page, "light-en-projects-dialog");
  await closeDialog(page);

  // 6) 64-track / 256-clip benchmark (dark/ko stress project)
  await applyPrefs(page, { theme: "dark", language: "ko" });
  summary.benchmark = await runBenchmark(page);
  writeFileSync(join(BENCH, "studio-timeline-bench.json"), JSON.stringify(summary.benchmark, null, 2));

  // 7) contrast report
  const violations = summary.contrast.reduce((n, c) => n + c.violationCount, 0);
  writeFileSync(join(BENCH, "studio-contrast.json"), JSON.stringify({ violations, audits: summary.contrast }, null, 2));
  summary.contrastViolations = violations;
  summary.finishedAt = new Date().toISOString();
  writeFileSync(join(EVIDENCE, "studio-evidence-summary.json"), JSON.stringify(summary, null, 2));
} finally {
  await browser.close();
}

console.log(JSON.stringify({
  screenshots: summary.screenshots.length,
  contrastViolations: summary.contrast.reduce((n, c) => n + c.violationCount, 0),
  contrastMin: summary.contrast.map((c) => ({ tag: c.tag, min: c.minRatio, checked: c.checked, skipped: c.skipped })),
  bench: summary.benchmark && {
    dom: summary.benchmark.dom,
    settled: summary.benchmark.settled,
    scroll: summary.benchmark.scroll,
    play: summary.benchmark.play,
    zoom: summary.benchmark.zoom,
    latency: summary.benchmark.actionLatencyMs,
  },
  errors: summary.errors.slice(0, 10),
}, null, 2));
