/* Replay Studio R5 — headless Chromium evidence harness.
 *
 * Captures the Replay screen matrix, audits WCAG AA contrast from computed
 * colours, drives keyboard-only flows (tab order, focus trap, Escape return,
 * timeline keys, highlight jump, range sliders, preset apply), inspects the
 * accessibility tree over CDP, checks reduced-motion behaviour, and measures a
 * 400-card stress library's render/selection/scroll responsiveness.
 *
 * Usage:
 *   REPLAY5_CHROME=/path/to/chrome REPLAY5_URL=http://127.0.0.1:5921 \
 *     REPLAY5_EVIDENCE=/mnt/ssd240/evidence/fullmoon-replay/r5 \
 *     node scripts/replaymod-r5-evidence.mjs
 */
import puppeteer from "puppeteer-core";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const CHROME = process.env.REPLAY5_CHROME || process.env.STUDIO_CHROME;
const BASE_URL = process.env.REPLAY5_URL || "http://127.0.0.1:5921";
const EVIDENCE = process.env.REPLAY5_EVIDENCE || "/mnt/ssd240/evidence/fullmoon-replay/r5";
const SHOTS = join(EVIDENCE, "shots");
const LARGE_COUNT = Number(process.env.REPLAY5_LARGE_COUNT || 400);

if (!CHROME) {
  console.error("REPLAY5_CHROME must point at a Chrome/Chromium executable");
  process.exit(2);
}
mkdirSync(SHOTS, { recursive: true });

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const summary = {
  startedAt: new Date().toISOString(),
  baseUrl: BASE_URL,
  chrome: CHROME,
  largeLibraryCount: LARGE_COUNT,
  scenarios: [],
  contrast: [],
  keyboard: {},
  accessibility: {},
  reducedMotion: {},
  largeLibrary: {},
  checks: [],
  errors: [],
};

function check(name, pass, detail) {
  summary.checks.push({ name, pass: Boolean(pass), detail });
  if (!pass) console.log(`FAIL ${name}`, detail === undefined ? "" : JSON.stringify(detail));
  else console.log(`PASS ${name}`);
}

async function waitFrames(page, count = 3) {
  await page.evaluate(
    (n) =>
      new Promise((resolve) => {
        let i = 0;
        const tick = () => (++i >= n ? resolve() : requestAnimationFrame(tick));
        requestAnimationFrame(tick);
      }),
    count,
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
      localStorage.removeItem("pinion.mock.replay-stress");
      localStorage.removeItem("pinion.mock.replay-bridge");
    },
    { theme, language },
  );
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.waitForSelector(".rail", { timeout: 20000 });
  await waitFrames(page, 6);
}

async function openReplay(page, { waitJumps = true } = {}) {
  await page.evaluate(() => {
    const items = [...document.querySelectorAll("button.rail-item")];
    const target = items.find((button) => /리플레이|Replays/i.test(button.textContent || ""));
    if (!target) throw new Error("Replay rail item not found");
    target.click();
  });
  await page.waitForSelector("[data-replay-root]", { timeout: 15000 });
  await page.waitForSelector("[data-replay-card]", { timeout: 15000 });
  await page.waitForSelector("[data-replay-send]", { timeout: 15000 });
  if (waitJumps) {
    await page.waitForFunction(() => document.querySelectorAll("[data-replay-jump]").length > 0, {
      timeout: 15000,
    });
  }
  await waitFrames(page, 6);
  await sleep(120);
}

async function shot(page, name) {
  const path = join(SHOTS, `${name}.png`);
  await page.screenshot({ path, type: "png" });
  summary.scenarios.push({ screenshot: `${name}.png` });
  return path;
}

async function measureReplay(page) {
  return page.evaluate(() => {
    const root = document.querySelector("[data-replay-root]");
    const text = root ? root.innerText : "";
    const forbidden = [/\.mcpr/i, /\.tmcpr/i, /\bJSON\b/i, /키프레임|쿼터니언|타임라인|브리지|\bIPC\b|keyframe|quaternion|timeline/i];
    const hits = forbidden.filter((re) => re.test(text)).map(String);
    return {
      viewport: { width: innerWidth, height: innerHeight },
      overflowX: Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth),
      cardCount: document.querySelectorAll("[data-replay-card]").length,
      markerCount: document.querySelectorAll("[data-replay-marker]").length,
      jumpCount: document.querySelectorAll("[data-replay-jump]").length,
      presetCount: document.querySelectorAll("[data-replay-preset]").length,
      bridgePresent: Boolean(document.querySelector("[data-replay-bridge]")),
      bridgeText: document.querySelector("[data-replay-bridge]")?.textContent?.trim() ?? "",
      title: document.querySelector(".replay-stage-title")?.textContent?.trim() ?? "",
      noticeText: document.querySelector(".replay-camera-status")?.textContent?.trim() ?? "",
      srStatusText: document.querySelector("[data-replay-sr-status]")?.textContent?.trim() ?? "",
      forbiddenTerms: hits,
    };
  });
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
    const cls =
      typeof el.className === "string" && el.className
        ? `.${el.className.trim().split(/\s+/).slice(0, 2).join(".")}`
        : "";
    return `${el.tagName.toLowerCase()}${id}${cls}`;
  };

  const checked = [];
  const violations = [];
  const skipped = { hidden: 0, unparsed: 0, noBackground: 0 };
  let gradientBackgrounds = 0;
  let minRatio = Infinity;
  const seen = new Set();

  const elements = document.querySelectorAll(".replay-screen *");
  for (const el of elements) {
    const ownText = [...el.childNodes]
      .filter((n) => n.nodeType === 3)
      .map((n) => n.textContent.trim())
      .join(" ")
      .trim();
    if (!ownText) continue;
    if (el.closest("[aria-hidden='true']")) {
      skipped.hidden++;
      continue;
    }
    if (el.disabled || el.closest("[disabled]")) {
      skipped.hidden++;
      continue;
    }
    if (!visible(el)) {
      skipped.hidden++;
      continue;
    }

    const cs = getComputedStyle(el);
    const fgRaw = parse(cs.color);
    if (!fgRaw) {
      skipped.unparsed++;
      continue;
    }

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
    if (!layers.length) {
      skipped.noBackground++;
      continue;
    }
    if (overGradient) gradientBackgrounds++;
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
    sampled: checked.slice(0, 6),
  };
};

async function contrastAudit(page, tag) {
  const result = await page.evaluate(CONTRAST_AUDIT);
  const record = { tag, ...result };
  summary.contrast.push(record);
  check(`contrast:${tag}`, result.violationCount === 0, {
    checked: result.checked,
    violations: result.violationCount,
    minRatio: result.minRatio,
  });
  return record;
}

/* ───────────────────────── keyboard flow ───────────────────────── */

async function axSnapshot(page) {
  const client = await page.createCDPSession();
  await client.send("Accessibility.enable");
  const { nodes } = await client.send("Accessibility.getFullAXTree");
  await client.detach();
  return nodes
    .filter((node) => !node.ignored)
    .map((node) => ({
      role: node.role?.value ?? "",
      name: node.name?.value ?? "",
      live: node.properties?.find((property) => property.name === "live")?.value?.value ?? null,
      atomic: node.properties?.find((property) => property.name === "atomic")?.value?.value ?? null,
      pressed: node.properties?.find((property) => property.name === "pressed")?.value?.value ?? null,
    }));
}

async function runKeyboardFlow(page) {
  await page.setViewport({ width: 1280, height: 800, deviceScaleFactor: 1 });
  await applyPrefs(page, { theme: "dark", language: "ko" });
  await openReplay(page);

  const keyboard = {};

  // 1) Real Tab traversal from the current rail item to a highlight jump chip.
  const rail = await page.evaluate(() => {
    const items = [...document.querySelectorAll("button.rail-item")];
    const target = items.find((button) => /리플레이/.test(button.textContent || ""));
    target?.focus();
    return { focused: document.activeElement?.textContent?.trim() ?? "" };
  });
  const tabOrder = [];
  let reachedJump = false;
  for (let step = 0; step < 40; step += 1) {
    await page.keyboard.press("Tab");
    const info = await page.evaluate(() => {
      const el = document.activeElement;
      return {
        tag: el?.tagName?.toLowerCase() ?? "",
        name:
          el?.getAttribute("aria-label") ||
          el?.textContent?.trim().replace(/\s+/g, " ").slice(0, 40) ||
          "",
        isJump: Boolean(el?.matches?.("[data-replay-jump]")),
        focusVisible: Boolean(el?.matches?.(":focus-visible")),
        outlineStyle: el ? getComputedStyle(el).outlineStyle : "",
        outlineWidth: el ? getComputedStyle(el).outlineWidth : "",
      };
    });
    tabOrder.push(info);
    if (info.isJump) {
      reachedJump = true;
      keyboard.jumpTarget = info;
      break;
    }
  }
  keyboard.railFocus = rail;
  keyboard.tabOrder = tabOrder;
  keyboard.reachedJumpByTab = reachedJump;
  check("keyboard:tab reaches highlight jump chip", reachedJump, { steps: tabOrder.length });
  check(
    "keyboard:focus ring is visible on jump chip",
    reachedJump &&
      keyboard.jumpTarget.focusVisible &&
      keyboard.jumpTarget.outlineStyle !== "none" &&
      keyboard.jumpTarget.outlineWidth !== "0px",
    keyboard.jumpTarget,
  );

  // 2) Enter on the jump chip announces via the sr-only status region.
  const markerLabel = await page.evaluate(
    () => document.activeElement?.querySelector(".replay-jump-label")?.textContent?.trim() ?? "",
  );
  await page.keyboard.press("Enter");
  await waitFrames(page, 4);
  const afterJump = await page.evaluate(() => ({
    pressed: document.activeElement?.getAttribute("aria-pressed"),
    srStatus: document.querySelector("[data-replay-sr-status]")?.textContent?.trim() ?? "",
    readout: document.querySelector(".replay-timeline-readout")?.textContent?.trim() ?? "",
    activeMarker: document.querySelector("[data-replay-marker][aria-pressed='true']")?.getAttribute("data-replay-marker") ?? null,
  }));
  keyboard.afterJump = { markerLabel, ...afterJump };
  check(
    "keyboard:Enter jumps and announces the marker",
    afterJump.pressed === "true" &&
      afterJump.srStatus.includes(markerLabel) &&
      afterJump.activeMarker !== null,
    afterJump,
  );

  // 3) Timeline rail keyboard scrubbing: End / Home / ArrowRight.
  await page.focus("[data-replay-timeline] .replay-timeline-rail");
  const readout = () =>
    page.evaluate(() => document.querySelector(".replay-timeline-readout")?.textContent?.trim() ?? "");
  await page.keyboard.press("End");
  await sleep(40);
  const endReadout = await readout();
  await page.keyboard.press("Home");
  await sleep(40);
  const homeReadout = await readout();
  await page.keyboard.press("ArrowRight");
  await sleep(40);
  const arrowReadout = await readout();
  keyboard.timeline = { endReadout, homeReadout, arrowReadout };
  check(
    "keyboard:timeline End/Home/ArrowRight move the playhead",
    endReadout === "00:42 / 00:42" && homeReadout === "00:00 / 00:42" && arrowReadout === "00:01 / 00:42",
    keyboard.timeline,
  );

  // 4) Range dialog: initial focus, Tab trap, slider arrow, Escape return.
  await page.focus("[data-replay-range-open]");
  await page.keyboard.press("Enter");
  await page.waitForSelector("#replay-range-pop", { visible: true, timeout: 5000 });
  await sleep(120);
  const dialogInitial = await page.evaluate(() => ({
    activeTag: document.activeElement?.tagName?.toLowerCase() ?? "",
    activeLabel: document.activeElement?.getAttribute("aria-label") ?? "",
    labelledby: document.querySelector("#replay-range-pop")?.getAttribute("aria-labelledby") ?? "",
    describedby: document.querySelector("#replay-range-pop")?.getAttribute("aria-describedby") ?? "",
    title: document.querySelector("#replay-range-title")?.textContent?.trim() ?? "",
    hint: document.querySelector("#replay-range-hint")?.textContent?.trim() ?? "",
    triggerControls: document.querySelector("[data-replay-range-open]")?.getAttribute("aria-controls") ?? "",
  }));
  keyboard.rangeDialogInitial = dialogInitial;
  check(
    "keyboard:range dialog opens focused on the start slider",
    dialogInitial.activeTag === "input" && dialogInitial.activeLabel === "시작",
    dialogInitial,
  );
  check(
    "a11y:range dialog exposes labelledby/describedby/aria-controls",
    dialogInitial.labelledby === "replay-range-title" &&
      dialogInitial.describedby === "replay-range-hint" &&
      dialogInitial.triggerControls === "replay-range-pop" &&
      dialogInitial.title.length > 0 &&
      dialogInitial.hint.length > 0,
    dialogInitial,
  );

  const activeDescriptor = () =>
    page.evaluate(() => {
      const el = document.activeElement;
      return {
        tag: el?.tagName?.toLowerCase() ?? "",
        cls: el?.className ?? "",
        label: el?.getAttribute("aria-label") ?? el?.textContent?.trim().slice(0, 24) ?? "",
        isClose: Boolean(el?.matches?.(".replay-range-close")),
        isSet: Boolean(el?.matches?.("[data-replay-range-set]")),
        isStartInput: Boolean(el?.matches?.("#replay-range-pop input[aria-label='시작']")),
        inDialog: Boolean(el?.closest?.("#replay-range-pop")),
      };
    });

  await page.keyboard.down("Shift");
  await page.keyboard.press("Tab");
  await page.keyboard.up("Shift");
  const shiftTab1 = await activeDescriptor();
  await page.keyboard.down("Shift");
  await page.keyboard.press("Tab");
  await page.keyboard.up("Shift");
  const shiftTab2 = await activeDescriptor();
  await page.keyboard.press("Tab");
  const tab1 = await activeDescriptor();
  await page.keyboard.press("Tab");
  const tab2 = await activeDescriptor();
  keyboard.rangeFocusTrap = { shiftTab1, shiftTab2, tab1, tab2 };
  check(
    "keyboard:Tab cycles inside the range dialog and wraps both ways",
    shiftTab1.isClose &&
      shiftTab2.isSet &&
      tab1.isClose &&
      tab2.isStartInput &&
      [shiftTab1, shiftTab2, tab1, tab2].every((entry) => entry.inDialog),
    keyboard.rangeFocusTrap,
  );

  await page.keyboard.press("ArrowRight");
  await sleep(60);
  const sliderAfterArrow = await page.evaluate(() => ({
    value: document.querySelector("#replay-range-pop input[aria-label='시작']")?.value ?? null,
    text: document.querySelector("#replay-range-pop input[aria-label='시작']")?.getAttribute("aria-valuetext") ?? null,
  }));
  keyboard.rangeSlider = sliderAfterArrow;
  check(
    "keyboard:range slider moves with ArrowRight",
    sliderAfterArrow.text === "00:01",
    sliderAfterArrow,
  );

  await shot(page, "06-replay-range-dialog-1280x800-dark");
  await contrastAudit(page, "dark-ko-range-dialog");

  await page.keyboard.press("Escape");
  await sleep(160);
  const afterEscape = await page.evaluate(() => ({
    dialogPresent: Boolean(document.querySelector("#replay-range-pop")),
    focusReturned: Boolean(document.activeElement?.matches?.("[data-replay-range-open]")),
  }));
  keyboard.afterEscape = afterEscape;
  check(
    "keyboard:Escape closes the range dialog and returns focus to its trigger",
    !afterEscape.dialogPresent && afterEscape.focusReturned,
    afterEscape,
  );

  // 5) Confirm a 00:01–00:42 range with the keyboard, then apply a preset.
  await page.keyboard.press("Enter");
  await page.waitForSelector("#replay-range-pop", { visible: true, timeout: 5000 });
  await sleep(100);
  await page.keyboard.press("ArrowRight");
  await sleep(40);
  await page.focus("[data-replay-range-set]");
  await page.keyboard.press("Enter");
  await sleep(140);
  const rangeText = await page.evaluate(
    () => document.querySelector("[data-replay-range-open]")?.textContent?.trim().replace(/\s+/g, " ") ?? "",
  );
  keyboard.rangeApplied = rangeText;
  check("keyboard:range can be confirmed from the dialog", /00:01/.test(rangeText) && /00:42/.test(rangeText), { rangeText });

  await page.focus("[data-replay-preset='orbit']");
  const focusRing = await page.evaluate(() => {
    const el = document.activeElement;
    const cs = el ? getComputedStyle(el) : null;
    return {
      focusVisible: Boolean(el?.matches?.(":focus-visible")),
      outlineStyle: cs?.outlineStyle ?? "",
      outlineWidth: cs?.outlineWidth ?? "",
    };
  });
  await page.keyboard.press("Enter");
  await page.waitForFunction(
    () => document.querySelector("[data-replay-preset='orbit']")?.getAttribute("aria-pressed") === "true",
    { timeout: 5000 },
  );
  await sleep(120);
  const afterPreset = await page.evaluate(() => {
    const status = document.querySelector(".replay-camera-status");
    return {
      role: status?.getAttribute("role") ?? "",
      live: status?.getAttribute("aria-live") ?? "",
      text: status?.textContent?.trim() ?? "",
      pressed: document.querySelector("[data-replay-preset='orbit']")?.getAttribute("aria-pressed") ?? "",
    };
  });
  keyboard.preset = { focusRing, afterPreset };
  check(
    "keyboard:preset applies with Enter and announces a live status",
    focusRing.focusVisible &&
      focusRing.outlineStyle !== "none" &&
      focusRing.outlineWidth !== "0px" &&
      afterPreset.role === "status" &&
      afterPreset.live === "polite" &&
      afterPreset.pressed === "true" &&
      afterPreset.text.length > 0,
    keyboard.preset,
  );
  await waitFrames(page, 4);
  await shot(page, "05-replay-keyboard-focus-1280x800-dark");

  summary.keyboard = keyboard;
}

/* ───────────────────────── AX tree audit ───────────────────────── */

async function runAccessibilityAudit(page) {
  await page.setViewport({ width: 1280, height: 800, deviceScaleFactor: 1 });
  await applyPrefs(page, { theme: "dark", language: "ko" });
  await openReplay(page);

  const baseTree = await axSnapshot(page);
  const buttons = baseTree.filter((node) => node.role === "button").map((node) => node.name);
  const statuses = baseTree.filter((node) => node.role === "status");
  const groups = baseTree.filter((node) => node.role === "group").map((node) => node.name);
  const unnamedButtons = baseTree
    .filter((node) => node.role === "button")
    .filter((node) => !node.name || !node.name.trim()).length;
  const requiredButtons = ["게임 중 표시 불러오기", "3인칭 궤도", "팔로우", "시네마틱 팬", "슬로우 줌", "Fullmoon Clip Studio로 보내기"];
  const missingButtons = requiredButtons.filter((name) => !buttons.some((candidate) => candidate.includes(name)));

  const accessibility = {
    base: {
      buttonCount: buttons.length,
      unnamedButtons,
      statusCount: statuses.length,
      liveStatuses: statuses.filter((node) => node.live === "polite").length,
      groups,
      missingButtons,
    },
  };

  await page.click("[data-replay-range-open]");
  await page.waitForSelector("#replay-range-pop", { visible: true, timeout: 5000 });
  await sleep(140);
  const dialogTree = await axSnapshot(page);
  const dialogs = dialogTree.filter((node) => node.role === "dialog").map((node) => node.name);
  accessibility.dialog = { dialogs };
  await page.keyboard.press("Escape");
  await sleep(120);

  check(
    "a11y:buttons are named and cover the one-click replay controls",
    missingButtons.length === 0 && unnamedButtons === 0,
    accessibility.base,
  );
  check(
    "a11y:live status regions are exposed",
    statuses.length > 0 && statuses.some((node) => node.live === "polite"),
    { statuses: statuses.slice(0, 5) },
  );
  check(
    "a11y:range dialog is exposed with its accessible name",
    dialogs.some((name) => name.includes("적용 구간 고르기")),
    accessibility.dialog,
  );
  check(
    "a11y:timeline rail is exposed as a named group",
    groups.some((name) => name.includes("하이라이트 타임바")),
    { groups },
  );
  summary.accessibility = accessibility;
}

/* ───────────────────────── reduced motion ───────────────────────── */

async function runReducedMotionAudit(page) {
  await page.setViewport({ width: 1280, height: 800, deviceScaleFactor: 1 });
  await page.emulateMediaFeatures([{ name: "prefers-reduced-motion", value: "reduce" }]);
  await applyPrefs(page, { theme: "dark", language: "ko" });
  await openReplay(page);
  const result = await page.evaluate(() => {
    const preset = document.querySelector("[data-replay-preset]");
    const card = document.querySelector("[data-replay-card]");
    const parseSeconds = (value) =>
      Math.max(
        0,
        ...String(value || "0s")
          .split(",")
          .map((part) => Number.parseFloat(part.trim()) || 0),
      );
    const presetStyle = preset ? getComputedStyle(preset) : null;
    const cardStyle = card ? getComputedStyle(card) : null;
    return {
      presetTransition: presetStyle?.transitionDuration ?? "",
      cardTransition: cardStyle?.transitionDuration ?? "",
      presetSeconds: parseSeconds(presetStyle?.transitionDuration),
      cardSeconds: parseSeconds(cardStyle?.transitionDuration),
      runningAnimations: document.getAnimations().filter((animation) => animation.playState === "running").length,
    };
  });
  summary.reducedMotion = result;
  check(
    "a11y:prefers-reduced-motion collapses replay transitions",
    result.presetSeconds <= 0.2 && result.cardSeconds <= 0.2,
    result,
  );
  await page.emulateMediaFeatures([{ name: "prefers-reduced-motion", value: "no-preference" }]);
}

/* ───────────────────────── large-library responsiveness ───────────────────────── */

async function runLargeLibraryBenchmark(page) {
  await page.setViewport({ width: 1280, height: 800, deviceScaleFactor: 1 });
  await applyPrefs(page, { theme: "dark", language: "ko" });
  await page.evaluate((count) => localStorage.setItem("pinion.mock.replay-stress", String(count)), LARGE_COUNT);
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.waitForSelector(".rail", { timeout: 20000 });
  await waitFrames(page, 4);

  const listStart = Date.now();
  await openReplay(page, { waitJumps: false });
  await page.waitForFunction(
    (count) => document.querySelectorAll("[data-replay-card]").length === count,
    { timeout: 20000 },
    LARGE_COUNT,
  );
  await page.waitForSelector(".replay-stage-title", { timeout: 10000 });
  const listRenderMs = Date.now() - listStart;

  const target = await page.evaluate((index) => {
    const cards = [...document.querySelectorAll("[data-replay-card]")];
    const card = cards[Math.min(cards.length - 1, index)];
    return {
      title: card?.querySelector(".replay-card-title")?.textContent?.trim() ?? "",
      count: cards.length,
    };
  }, Math.floor(LARGE_COUNT / 3));

  const selectStart = Date.now();
  await page.evaluate((index) => {
    const cards = [...document.querySelectorAll("[data-replay-card]")];
    cards[Math.min(cards.length - 1, index)]?.click();
  }, Math.floor(LARGE_COUNT / 3));
  await page.waitForFunction(
    (title) => document.querySelector(".replay-stage-title")?.textContent?.trim() === title,
    { timeout: 10000 },
    target.title,
  );
  const selectionMs = Date.now() - selectStart;

  const scroll = await page.evaluate(async () => {
    const list = document.querySelector(".replay-card-list");
    const deltas = [];
    let last = performance.now();
    const start = last;
    await new Promise((resolve) => {
      const tick = (now) => {
        deltas.push(now - last);
        last = now;
        const max = Math.max(1, list.scrollHeight - list.clientHeight);
        list.scrollTop = (list.scrollTop + 180) % max;
        if (now - start >= 600) resolve();
        else requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });
    const sorted = [...deltas].sort((a, b) => a - b);
    const mean = sorted.reduce((a, b) => a + b, 0) / Math.max(1, sorted.length);
    const at = (p) => sorted[Math.min(sorted.length - 1, Math.floor(p * (sorted.length - 1)))] ?? 0;
    return {
      frames: sorted.length,
      meanMs: +mean.toFixed(2),
      fps: +(1000 / Math.max(0.001, mean)).toFixed(1),
      p95Ms: +at(0.95).toFixed(2),
      maxMs: +(sorted[sorted.length - 1] ?? 0).toFixed(2),
      over33ms: sorted.filter((value) => value > 33.34).length,
    };
  });

  const layout = await page.evaluate(() => ({
    cardCount: document.querySelectorAll("[data-replay-card]").length,
    domNodes: document.querySelectorAll("*").length,
    overflowX: Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth),
    scrollHeight: document.querySelector(".replay-card-list")?.scrollHeight ?? 0,
  }));

  await page.screenshot({ path: join(SHOTS, "07-replay-large-library-1280x800-dark.png"), type: "png" });
  summary.scenarios.push({ screenshot: "07-replay-large-library-1280x800-dark.png" });

  await page.evaluate(() => localStorage.removeItem("pinion.mock.replay-stress"));

  const result = {
    requested: LARGE_COUNT,
    rendered: layout.cardCount,
    listRenderMs,
    selectionMs,
    scroll,
    domNodes: layout.domNodes,
    overflowX: layout.overflowX,
    scrollHeight: layout.scrollHeight,
    selectedTitle: target.title,
  };
  summary.largeLibrary = result;
  check(
    "large-library:all cards render without horizontal overflow",
    result.rendered === LARGE_COUNT && result.overflowX === 0,
    { rendered: result.rendered, overflowX: result.overflowX },
  );
  check(
    "large-library:selection stays responsive",
    result.selectionMs < 1500,
    { selectionMs: result.selectionMs },
  );
  check(
    "large-library:scrolling stays smooth on the UI thread",
    result.scroll.meanMs < 34 && result.scroll.fps >= 29,
    result.scroll,
  );
  return result;
}

/* ───────────────────────── main ───────────────────────── */

const browser = await puppeteer.launch({
  executablePath: CHROME,
  headless: "new",
  args: [
    "--no-sandbox",
    "--disable-dev-shm-usage",
    "--force-device-scale-factor=1",
    "--font-render-hinting=none",
  ],
  defaultViewport: { width: 1600, height: 1000, deviceScaleFactor: 1 },
});

try {
  const page = await browser.newPage();
  page.on("pageerror", (error) => summary.errors.push(`pageerror: ${error.message}`));
  page.on("console", (message) => {
    if (message.type() === "error") summary.errors.push(`console: ${message.text()}`);
  });

  await page.goto(BASE_URL, { waitUntil: "domcontentloaded" });
  await page.waitForSelector(".rail", { timeout: 20000 });

  const scenarios = [
    { file: "01-replay-1600x1000-dark", width: 1600, height: 1000, theme: "dark", language: "ko" },
    { file: "02-replay-1280x800-dark", width: 1280, height: 800, theme: "dark", language: "ko" },
    { file: "03-replay-1600x1000-light", width: 1600, height: 1000, theme: "light", language: "ko" },
    { file: "04-replay-1280x800-light-en", width: 1280, height: 800, theme: "light", language: "en" },
  ];
  for (const scenario of scenarios) {
    await page.setViewport({ width: scenario.width, height: scenario.height, deviceScaleFactor: 1 });
    await applyPrefs(page, { theme: scenario.theme, language: scenario.language });
    await openReplay(page);
    const measured = await measureReplay(page);
    await page.screenshot({ path: join(SHOTS, `${scenario.file}.png`), type: "png" });
    summary.scenarios.push({ file: `${scenario.file}.png`, ...scenario, ...measured });
    check(
      `scenario:${scenario.file}`,
      measured.overflowX === 0 &&
        measured.markerCount > 0 &&
        measured.jumpCount > 0 &&
        measured.presetCount === 4 &&
        measured.forbiddenTerms.length === 0,
      measured,
    );
    await contrastAudit(page, `${scenario.theme}-${scenario.language}-${scenario.width}x${scenario.height}`);
  }

  await runKeyboardFlow(page);
  await runAccessibilityAudit(page);
  await runReducedMotionAudit(page);
  await runLargeLibraryBenchmark(page);

  const failed = summary.checks.filter((entry) => !entry.pass);
  summary.passed = summary.checks.length - failed.length;
  summary.failed = failed.length;
  summary.finishedAt = new Date().toISOString();
  writeFileSync(join(EVIDENCE, "r5-ui-audit.json"), JSON.stringify(summary, null, 2));
  writeFileSync(
    join(EVIDENCE, "log-r5-ui.txt"),
    [
      ...summary.checks.map((entry) => `${entry.pass ? "PASS" : "FAIL"} ${entry.name}`),
      `TOTAL checks=${summary.checks.length} passed=${summary.passed} failed=${summary.failed}`,
      `CONTRAST audits=${summary.contrast.length} violations=${summary.contrast.reduce((n, c) => n + c.violationCount, 0)}`,
      `KEYBOARD tabSteps=${summary.keyboard.tabOrder?.length ?? 0} reachedJump=${summary.keyboard.reachedJumpByTab}`,
      `LARGE rendered=${summary.largeLibrary.rendered} listMs=${summary.largeLibrary.listRenderMs} selectMs=${summary.largeLibrary.selectionMs} scrollFps=${summary.largeLibrary.scroll?.fps}`,
      `ERRORS ${summary.errors.length}`,
      "",
    ].join("\n"),
  );
  console.log(JSON.stringify({ checks: summary.checks.length, passed: summary.passed, failed: summary.failed, errors: summary.errors.length }));
  if (summary.failed > 0) process.exitCode = 1;
} catch (error) {
  summary.errors.push(`fatal: ${error?.stack || error}`);
  writeFileSync(join(EVIDENCE, "r5-ui-audit.json"), JSON.stringify(summary, null, 2));
  console.error(error);
  process.exitCode = 1;
} finally {
  await browser.close();
}
