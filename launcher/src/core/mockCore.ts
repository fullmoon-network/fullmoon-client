/* ─────────────────────────────────────────────────────────────
   mockCore.ts — standalone implementation of the PinionCore
   contract (PLAN §4). Simulates the real Rust core with honest
   latency, staged installs, streamed game logs and device-code
   polling. Swap this file for tauri-specta bindings and the UI
   never notices.
   ───────────────────────────────────────────────────────────── */

import type {
  Account,
  AuthStatus,
  Clip,
  ClipSettings,
  ClipStorageStats,
  ClipCleanupResult,
  ClipStatus,
  CoreClipSettings,
  Cosmetic,
  CosmeticSlot,
  CoreEventName,
  CoreEvents,
  DeviceCodePrompt,
  GameState,
  HudConfig,
  Instance,
  InstancePatch,
  InstanceSpec,
  InstallStage,
  InstalledMod,
  JavaRuntime,
  LaunchOpts,
  Loadout,
  LogLevel,
  ModCatalog,
  NewsItem,
  ShaderStatus,
  WalletInfo,
  WalletTx,
  PinionCore,
  ReplayBridgeApplyResult,
  ReplayBridgeSnapshot,
  ReplayCameraPreset,
  ReplayEditResult,
  ReplayHighlightRequest,
  ReplayInspection,
  ReplayMarker,
  ReplayMediaItem,
  ReplayPresetRequest,
  ReplayStudioHandoff,
  ReplayStudioRequest,
  ServerEntry,
  ServerStatus,
  Settings,
  VersionSummary,
} from "./bindings";
import { clipSettingsView } from "./clipView";
import type {
  StudioAsset,
  StudioMediaImportResult,
  StudioPeaks,
  StudioPreviewTrimRequest,
  StudioPreviewTrimResult,
  StudioMarker,
  StudioProject,
  StudioProjectSummary,
  StudioProxy,
  StudioRenderRequest,
  StudioRenderResult,
} from "../studio/types";
import { isAnchor } from "./hud";
import { levelOf } from "./logLevel";
import { loadState, saveState } from "./persistence";
import BRAND from "../brand";
import { assetKindForMime, stereoDownmixPeak } from "../studio/model";
import { decodeProjectFile, decodeProjectValue, encodeProjectFile, snapshotProjectForRecovery } from "../studio/projectFile";

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** The capture rig's canned ping answer, when it has set one. */
function rigPing(): { players: number; maxPlayers: number; pingMs: number } | null {
  try {
    const raw = localStorage.getItem("fullmoon.rig.ping");
    if (!raw) return null;
    const v = JSON.parse(raw) as { players?: unknown; maxPlayers?: unknown; pingMs?: unknown };
    const n = (x: unknown) => (typeof x === "number" && Number.isFinite(x) ? x : 0);
    return { players: n(v.players), maxPlayers: n(v.maxPlayers), pingMs: n(v.pingMs) };
  } catch {
    return null;
  }
}
const latency = () => sleep(90 + Math.random() * 160);
const uid = () =>
  "xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx".replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0;
    return (c === "x" ? r : (r & 0x3) | 0x8).toString(16);
  });
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** Decode a browser blob URL with WebAudio so the MockCore path gets the same
 *  full-bandwidth peak and 160-bucket waveform the Rust `studio_peaks`
 *  command computes. Returns null for video/unsupported containers. */
async function decodedAudioPeaks(
  url: string | undefined,
  bucketCount = 160,
): Promise<{ peak: number; buckets: number[]; channels: number } | null> {
  if (!url || typeof window === "undefined" || typeof fetch !== "function") return null;
  const w = window as typeof window & {
    webkitOfflineAudioContext?: typeof OfflineAudioContext;
    webkitAudioContext?: typeof AudioContext;
  };
  const Offline = w.OfflineAudioContext ?? w.webkitOfflineAudioContext;
  const Audio = w.AudioContext ?? w.webkitAudioContext;
  if (!Offline && !Audio) return null;
  const ctx: OfflineAudioContext | AudioContext = Offline
    ? new Offline(1, 1, 48000)
    : new Audio();
  try {
    const response = await fetch(url);
    if (!response.ok) return null;
    const bytes = await response.arrayBuffer();
    const decoded = await ctx.decodeAudioData(bytes.slice(0));
    if (!decoded.length) return null;
    const channels = Array.from({ length: decoded.numberOfChannels }, (_, index) =>
      decoded.getChannelData(index),
    );
    const peak = stereoDownmixPeak(channels);
    /* Keep the 160-bucket waveform mono-compatible like Rust's -ac 1 peaks
     * extraction, but normalize must use the stereo-downmix peak above so
     * quad/5.1/7.1 assets match `analyze_audio_peak()` in studio.rs. */
    const buckets = new Array<number>(bucketCount).fill(0);
    const scale = channels.length ? 1 / channels.length : 0;
    for (let frame = 0; frame < decoded.length; frame++) {
      let sample = 0;
      for (const channel of channels) sample += channel[frame] * scale;
      const level = Math.abs(sample);
      const bucket = Math.min(bucketCount - 1, Math.floor((frame * bucketCount) / decoded.length));
      if (level > buckets[bucket]) buckets[bucket] = level;
    }
    return {
      peak: Number.isFinite(peak) ? Math.max(0, peak) : 0,
      buckets: buckets.map((value) => Math.round(Math.min(1, value) * 1000) / 1000),
      channels: decoded.numberOfChannels,
    };
  } catch {
    return null;
  } finally {
    if (!Offline) void (ctx as AudioContext).close().catch(() => {});
  }
}

/* ── seed data ─────────────────────────────────────────────── */

const SEED_ACCOUNTS: Account[] = [
  {
    uuid: "8f3c2a10-7b6e-4d9a-9c1f-2e5a7d4b1a01",
    username: "BlackCow",
    skinHue: 212,
    skinUrl: "/skins/blackcow.png",
    source: "microsoft",
    capes: ["aero-cape"],
  },
  {
    uuid: "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d",
    username: "Alex",
    skinHue: 142,
    skinUrl: null,
    source: "imported",
    capes: [],
  },
];

const SEED_INSTANCES: Instance[] = [
  {
    id: "inst-main",
    name: `${BRAND.name} 26.1.2`,
    versionId: "26.1.2",
    loader: "fabric",
    installed: true,
    installing: null,
    memoryMb: 6144,
    iconHue: 216,
    createdAt: new Date(Date.now() - 86400e3 * 21).toISOString(),
    lastPlayedAt: new Date(Date.now() - 86400e3 * 1.2).toISOString(),
    quickPlayServer: null,
  },
  {
    id: "inst-lab",
    name: "Snapshot Lab",
    versionId: "26.2-pre1",
    loader: "fabric",
    installed: false,
    installing: null,
    memoryMb: 4096,
    iconHue: 268,
    createdAt: new Date(Date.now() - 86400e3 * 4).toISOString(),
    lastPlayedAt: null,
    quickPlayServer: null,
  },
];

const VERSIONS: VersionSummary[] = [
  { id: "26.1.2", type: "release", releaseTime: "2026-06-18", isTarget: true },
  { id: "26.1.1", type: "release", releaseTime: "2026-05-29", isTarget: false },
  { id: "26.1.0", type: "release", releaseTime: "2026-05-08", isTarget: false },
  { id: "25.4.2", type: "release", releaseTime: "2026-02-12", isTarget: false },
  { id: "26.2-pre1", type: "snapshot", releaseTime: "2026-07-16", isTarget: false },
  { id: "26.2-snapshot-7", type: "snapshot", releaseTime: "2026-07-09", isTarget: false },
  { id: "26.2-snapshot-6", type: "snapshot", releaseTime: "2026-07-02", isTarget: false },
];

const MOD_CATALOG: ModCatalog = {
  mods: [
    {
      id: "pinion-hud",
      name: `${BRAND.name} HUD`,
      version: "1.0.0",
      description:
        "우리 Fabric 모드. FPS·CPS·키스트로크·좌표·장비·포션·핑 HUD와 인게임 설정 GUI, 줌, 풀브라이트, 코스메틱 렌더.",
      kind: "hud",
      ours: true,
      compatible: true,
      note: null,
    },
    {
      id: "sodium",
      name: "Sodium",
      version: "0.7.2",
      description: "렌더 파이프라인 재작성. 청크 렌더링 최대 ~10배, 프레임 타임 안정화.",
      kind: "perf",
      ours: false,
      compatible: true,
      note: null,
    },
    {
      id: "iris",
      name: "Iris",
      version: "1.11.3",
      description: "Fabric용 쉐이더 로더. Sodium 위에서 동작해요.",
      kind: "perf",
      ours: false,
      compatible: true,
      note: null,
      defaultEnabled: false,
    },
    {
      id: "lithium",
      name: "Lithium",
      version: "0.15.1",
      description: "게임 로직 최적화 — 틱·AI·물리·청크 직렬화. 시각적 변화 없이 TPS 개선.",
      kind: "perf",
      ours: false,
      compatible: true,
      note: null,
    },
    {
      id: "fabric-api",
      name: "Fabric API",
      version: "0.115.0",
      description: "Fabric 모드 공용 API. 번들 모드들의 필수 의존성.",
      kind: "lib",
      ours: false,
      compatible: true,
      note: null,
    },
  ],
};

const COSMETICS: Cosmetic[] = [
  { id: "aero-cape", slot: "cape", name: "아에로 케이프", rarity: "rare", hue: 214, desc: `비행 깃털 문양을 수놓은 ${BRAND.name} 기본 케이프.`, capeUrl: "/capes/aero-cape.png" },
  { id: "ember-cape", slot: "cape", name: "엠버 케이프", rarity: "epic", hue: 22, desc: "불씨가 낙엽처럼 흩날리는 자수.", capeUrl: "/capes/ember-cape.png" },
  { id: "void-cape", slot: "cape", name: "보이드 케이프", rarity: "legendary", hue: 272, desc: "끝없이 가라앉는 별먼지 그라데이션.", capeUrl: "/capes/void-cape.png" },
  { id: "mint-cape", slot: "cape", name: "민트 케이프", rarity: "common", hue: 152, desc: "산뜻한 단색. 조용한 취향.", capeUrl: "/capes/mint-cape.png" },
  { id: "regal-cape", slot: "cape", name: "리갈 케이프", rarity: "epic", hue: 46, desc: "금실 테두리의 의전용 케이프.", capeUrl: "/capes/regal-cape.png" },
  { id: "gale-wings", slot: "wings", name: "질풍 날개", rarity: "epic", hue: 200, desc: "바람을 가르는 6엽 깃털 날개.", capeUrl: null },
  { id: "dusk-wings", slot: "wings", name: "황혼 날개", rarity: "rare", hue: 318, desc: "노을빛으로 물든 겹깃.", capeUrl: null },
  { id: "sprout-wings", slot: "wings", name: "새싹 날개", rarity: "common", hue: 110, desc: "작지만 싱그럽게 파닥여요.", capeUrl: null },
  { id: "eclipse-wings", slot: "wings", name: "이클립스 날개", rarity: "legendary", hue: 258, desc: "일식의 코로나를 형상화한 광륜 날개.", capeUrl: null },
  { id: "comet-trail", slot: "trail", name: "혜성 꼬리", rarity: "rare", hue: 190, desc: "지나간 자리에 푸른 입자를 남겨요.", capeUrl: null },
  { id: "petal-trail", slot: "trail", name: "꽃잎 궤적", rarity: "common", hue: 340, desc: "발걸음마다 꽃잎이 흩어져요.", capeUrl: null },
  { id: "static-trail", slot: "trail", name: "스태틱 궤적", rarity: "epic", hue: 56, desc: "전기 스파크가 튀는 잔광.", capeUrl: null },
];

const NEWS: NewsItem[] = [
  {
    id: "n1",
    tag: "update",
    title: `${BRAND.name} 1.0 — 만월의 정원으로`,
    summary: `첫 정식 릴리스예요. 26.1.2 대상, Fabric 번들, 풀문 HUD와 브리지를 담았어요. 만월 아래, 모두가 모이는 정원.`,
    date: "2026-07-20",
    hue: 45,
    featured: true,
    url: null,
  },
  {
    id: "n2",
    tag: "dev",
    title: "로비 리뉴얼 — 만월궁이 다시 떠오르는 중",
    summary: "백악 벽과 곡선 지붕의 히메지형 궁궐. 워프 메뉴(K)로 정문에서 바로 이동하세요.",
    date: "2026-07-17",
    hue: 258,
    featured: false,
    url: null,
  },
  {
    id: "n3",
    tag: "cosmetic",
    title: "패치노트 — 야생 첫 시즌 밸런스",
    summary: "몹 난이도 곡선과 드롭 테이블을 조정했어요. 재화 반영 내역은 런처 대시보드의 재화 탭에서 볼 수 있어요.",
    date: "2026-07-14",
    hue: 170,
    featured: false,
    url: "https://discord.gg/C5CnftJhcs",
  },
  {
    id: "n4",
    tag: "event",
    title: "보름달 채집축제 — 이번 달 보름날 밤 8시",
    summary: "광장에 뜨는 달 조각을 모아 한정 코스메틱으로 교환하세요. 일정은 디스코드 공지 채널에서 확인해 주세요.",
    date: "2026-07-10",
    hue: 45,
    featured: false,
    url: null,
  },
  {
    id: "n5",
    tag: "update",
    title: `${BRAND.name} HUD 프리뷰: 키스트로크 & 포션 타이머`,
    summary: "인게임 모듈 두 개가 런처 설정과 실시간으로 맞춰져요. hud.json 계약도 공개했어요.",
    date: "2026-07-06",
    hue: 22,
    featured: false,
    url: null,
  },
];

const SERVERS: ServerEntry[] = [
  { id: "s1", name: "로비", address: "play.fullmoon.ink", motd: "만월의 정원 — 26.1.2", players: 14, maxPlayers: 30, pingMs: 9, hue: 45 },
  { id: "s2", name: "야생", address: "play.fullmoon.ink", motd: "시즌 1 — 첫 야생", players: 37, maxPlayers: 30, pingMs: 11, hue: 170 },
  { id: "s3", name: "훈련장", address: "play.fullmoon.ink", motd: "전투·점프맵 훈련장", players: 8, maxPlayers: 30, pingMs: 10, hue: 270 },
];

const JAVA_RUNTIMES: JavaRuntime[] = [
  { path: "C:\\Program Files\\Java\\jdk-25", version: "25.0.3", vendor: "Oracle JDK", arch: "x64", recommended: true },
  { path: "C:\\Program Files\\Eclipse Adoptium\\jdk-21.0.5", version: "21.0.5", vendor: "Temurin", arch: "x64", recommended: false },
  { path: "C:\\Program Files\\Zulu\\zulu-17", version: "17.0.11", vendor: "Azul Zulu", arch: "x64", recommended: false },
];

const DEFAULT_SETTINGS: Settings = {
  javaPath: JAVA_RUNTIMES[0].path,
  javaArgs: "-XX:+UseG1GC -XX:+ParallelRefProcEnabled -XX:MaxGCPauseMillis=200",
  memoryMb: 6144,
  concurrency: 8,
  theme: "dark",
  accent: "gilt",
  language: "ko",
  telemetry: false,
};

/* Wallet fixtures use the economy backend's own TX_LABELS vocabulary
   (coin-bridge-bot/src/economy/cardTheme.js) — a launcher panel that
   renames 출석 보상 or 알바 is a panel that drifts from the bot. */
const WALLET: WalletInfo = { currency: "원", balance: 128450, updatedAt: "2026-08-22T21:40:00Z" };

const TXS: WalletTx[] = [
  { delta: -3500, reason: "discord.shop.buy", label: "상점 구매", balanceAfter: 128450, at: "2026-08-22T20:12:00Z" },
  { delta: 1200, reason: "discord.daily", label: "출석 보상", balanceAfter: 131950, at: "2026-08-22T09:02:00Z" },
  { delta: 800, reason: "discord.work", label: "알바", balanceAfter: 130750, at: "2026-08-21T23:30:00Z" },
  { delta: 640, reason: "discord.drop.pick", label: "돈뿌리기 줍기", balanceAfter: 129950, at: "2026-08-21T22:58:00Z" },
  { delta: 320, reason: "discord.chat", label: "채팅 활동", balanceAfter: 129310, at: "2026-08-21T21:47:00Z" },
];

/* The layout the real core hands out, which is `catalog.json`'s `defaultHud` — itself pinned to the
   client's own element constructors by `scripts/hud-contract.test.ts`. Restated rather than imported
   so this file stays a standalone stand-in, and wrong the moment it drifts. */
const DEFAULT_HUD: HudConfig = {
  elements: {
    coords: { enabled: true, anchor: "TOP_LEFT", offsetX: 8, offsetY: 8, scale: 1 },
    fps: { enabled: true, anchor: "TOP_LEFT", offsetX: 8, offsetY: 28, scale: 1 },
    ping: { enabled: true, anchor: "TOP_RIGHT", offsetX: 8, offsetY: 28, scale: 1 },
    clock: { enabled: true, anchor: "TOP_RIGHT", offsetX: 8, offsetY: 8, scale: 1 },
    keystrokes: { enabled: true, anchor: "BOTTOM_RIGHT", offsetX: 8, offsetY: 8, scale: 1 },
    tps: { enabled: false, anchor: "TOP_RIGHT", offsetX: 8, offsetY: 48, scale: 1 },
    armor: { enabled: false, anchor: "BOTTOM_LEFT", offsetX: 16, offsetY: 56, scale: 1 },
    effects: { enabled: false, anchor: "TOP_RIGHT", offsetX: 16, offsetY: 134, scale: 1 },
    season: { enabled: true, anchor: "TOP_LEFT", offsetX: 8, offsetY: 48, scale: 1 },
    darkzone: { enabled: true, anchor: "BOTTOM_CENTER", offsetX: 0, offsetY: 86, scale: 1 },
  },
  gridSnap: 4,
};

const DEFAULT_LOADOUT: Loadout = { cape: "aero-cape", wings: null, trail: null };

/** The stored half of a HUD layout over the default, keyed by element id, ignoring a gridSnap the
 *  editor could not divide by. Anything stored under an id this build cannot name is carried
 *  through untouched: it belongs to a client newer than this launcher. */
function mergeHud(stored: unknown): HudConfig {
  const base: HudConfig = {
    elements: Object.fromEntries(
      Object.entries(DEFAULT_HUD.elements).map(([id, e]) => [id, { ...e }]),
    ),
    gridSnap: DEFAULT_HUD.gridSnap,
  };
  if (!stored || typeof stored !== "object") return base;
  const disk = stored as Partial<HudConfig>;
  for (const [id, e] of Object.entries(disk.elements ?? {})) {
    if (e && isAnchor(String(e.anchor)) && Number.isFinite(e.scale) && e.scale > 0) {
      base.elements[id] = { ...e };
    }
  }
  if (Number.isFinite(disk.gridSnap) && (disk.gridSnap as number) > 0) {
    base.gridSnap = Math.trunc(disk.gridSnap as number);
  }
  return base;
}

/* ── install simulation tables ─────────────────────────────── */

const STAGE_WEIGHTS: Record<Exclude<InstallStage, "done">, number> = {
  manifest: 4,
  libraries: 26,
  assets: 30,
  jre: 18,
  fabric: 12,
  mods: 10,
};

const STAGE_FILES: Record<Exclude<InstallStage, "done">, string[]> = {
  manifest: ["version_manifest_v2.json", "26.1.2.json"],
  libraries: [
    "client.jar",
    "net/fabricmc/fabric-loader/0.17.2/fabric-loader-0.17.2.jar",
    "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar",
    "com/google/guava/guava/33.2.1/guava-33.2.1.jar",
    "net/minecraft/minecraft-merged-26.1.2.jar",
    "org/ow2/asm/asm-9.7.1.jar",
  ],
  assets: [
    "indexes/26.json",
    "objects/4f/4f9a…c1.lang",
    "objects/9b/9b2e…a7.ogg",
    "objects/d1/d1cc…3f.png",
    "objects/77/77aa…e9.ogg",
    "objects/30/30fe…b2.png",
  ],
  jre: ["jre-25+7-windows-x64.tar.gz", "bin/java.exe", "lib/modules"],
  fabric: [
    "intermediary/26.1.2/mappings.tiny",
    "fabric-loader-0.17.2.jar (install)",
    "fabric-api-0.115.0.jar",
  ],
  mods: ["pinion-hud-1.0.0.jar", "sodium-0.7.2.jar", "lithium-0.15.1.jar"],
};

/* ── boot log script ───────────────────────────────────────── */

/* Whole lines in the shape the game prints them, carrying the level the game itself printed. What
   the console makes of one is then derived by `levelOf`, the way the real core derives it, so a line
   accented out here is a line the running game would really have got accented. Our client's own
   lines carry `(Fullmoon/…)`; their text is its real output (i3/docs/evidence/p9r-live-client.log). */
interface LogLine { delay: number; level: "INFO" | "WARN" | "DEBUG" | "ERROR"; thread: string; text: string }

function bootScript(version: string, server: string | null): LogLine[] {
  const L = (delay: number, thread: string, text: string, level: LogLine["level"] = "INFO"): LogLine =>
    ({ delay, level, thread, text });
  const lines: LogLine[] = [
    L(120, "main", `Loading Minecraft ${version} with Fabric Loader 0.17.2`),
    L(180, "main", "Loading 4 mods:"),
    L(60, "main", "\t- fabric-api 0.115.0"),
    L(40, "main", "\t- fullmoon 3.0.0"),
    L(40, "main", "\t- lithium 0.15.1"),
    L(40, "main", "\t- sodium 0.7.2"),
    L(210, "main", "SpongePowered MIXIN Subsystem Version=0.8.7"),
    L(140, "main", "Compatibility level: JAVA_25"),
    L(330, "main", "Applying 214 mixins... done (812 ms)"),
    L(260, "Render thread", "Backend library: LWJGL version 3.3.3"),
    L(190, "Render thread", "OpenGL Vendor: NVIDIA Corporation"),
    L(90, "Render thread", "OpenGL Renderer: NVIDIA GeForce RTX 4070/PCIe/SSE2"),
    L(90, "Render thread", "OpenGL Version: 4.6.0 NVIDIA 561.09"),
    L(520, "Render thread", "Reloading ResourceManager: Default, Fabric Mods"),
    L(420, "Render thread", "(Fullmoon/Hud) Adopted hud.json edited outside the game: 8 element(s), mtime 1"),
    L(610, "Worker-Main-3", "Baking models: 21468 models in 748 ms"),
    L(280, "Render thread", "Ambiguity between arguments [teleport, location] and [teleport, targets]", "WARN"),
    L(340, "Render thread", "Created: 1024x512x4 minecraft:textures/atlas/blocks.png-atlas"),
    L(150, "Render thread", "Created: 256x128x4 minecraft:textures/atlas/signs.png-atlas"),
    L(290, "Render thread", "Sound engine started (OpenAL Soft 1.23.1)"),
    L(220, "Render thread", "Narrator library successfully loaded"),
    L(510, "Server thread", `Starting integrated minecraft server version ${version}`),
    L(380, "Server thread", 'Preparing level "world"'),
    L(300, "Server thread", "Preparing spawn area: 34%"),
    L(300, "Server thread", "Preparing spawn area: 78%"),
    L(300, "Server thread", "Preparing spawn area: 100%"),
    L(240, "Server thread", "Time elapsed: 2401 ms"),
  ];
  if (server) {
    lines.push(
      L(420, "Render thread", `Connecting to ${server}, 25565`),
      L(380, "Netty Client IO #1", "Handshake complete — protocol 773"),
      L(320, "Render thread", "Joined server hub. 40 chunks loaded."),
      L(360, "Render thread", "(Fullmoon/Channel) Sent fullmoon:v1 hello (proto 1)"),
      L(240, "Render thread", "(Fullmoon/Channel) Received fullmoon:v1 welcome (server proto 1, mode ACTIVE)"),
    );
  } else {
    lines.push(
      L(360, "Render thread", 'Loaded 0 advancements, world "world" ready'),
      L(300, "Render thread", "Singleplayer session started."),
    );
  }
  return lines;
}

/* Fabric prints a named logger as `[thread/LEVEL] (Name) msg` and the game's own as
   `[thread/LEVEL]: msg`; the tag in the first form is what `levelOf` reads as ours. */
const composed = (line: LogLine): string =>
  `[${line.thread}/${line.level}]${line.text.startsWith("(Fullmoon/") ? " " : ": "}${line.text}`;

const AMBIENT_LOGS: LogLine[] = [
  { delay: 0, level: "DEBUG", thread: "Worker-Main-5", text: "Chunk system: updated 12 chunk tickets" },
  { delay: 0, level: "INFO", thread: "Render thread", text: "[CHAT] <Steve> o/" },
  {
    delay: 0,
    level: "INFO",
    thread: "Render thread",
    text: "(Fullmoon/Map) Map open: 226x140 cells at 2 blocks per cell, 6 published route(s) in minecraft:overworld",
  },
  { delay: 0, level: "DEBUG", thread: "Server thread", text: "Autosave started" },
  { delay: 0, level: "INFO", thread: "Render thread", text: "Loaded 214 advancements" },
  {
    delay: 0,
    level: "WARN",
    thread: "Render thread",
    text: "Can't keep up! Is the server overloaded? Running 2037ms behind",
  },
  { delay: 0, level: "DEBUG", thread: "Netty Epoll IO #2", text: "Keep-alive RTT 22 ms" },
  {
    delay: 0,
    level: "INFO",
    thread: "Render thread",
    text: "(Fullmoon/Map) Map route chosen: palace_gate at 500 -100 in world",
  },
];

/* ── the mock core ─────────────────────────────────────────── */

type Handler<E extends CoreEventName> = (payload: CoreEvents[E]) => void;

export class MockCore implements PinionCore {
  private accounts: Account[];
  private activeUuid: string | null;
  private instances: Instance[];
  private modEnabled: Record<string, Record<string, boolean>>;
  private modFavorite: Record<string, Record<string, boolean>>;
  private settings: Settings;
  private loadouts: Record<string, Loadout>;
  private hudConfigs: Record<string, HudConfig>;
  private servers: ServerEntry[];
  private clips: Clip[] = [
    {
      id: "clip-demo-pubg",
      game: "pubg",
      events: [
        { kind: "kill", offsetS: 19.4 },
        { kind: "headshot", offsetS: 19.6 },
        { kind: "knock", offsetS: 22.1 },
        { kind: "chicken_dinner", offsetS: 25.8 },
      ],
      clipStartUtc: "2026-12-26T11:29:30.000Z",
      replay: {
        map: "Erangel",
        gameMode: "squad-fpp",
        kills: 5,
        rank: 1,
        totalPlayers: 64,
        matchId: "match.bro.official.pc-2018-demo",
        startedAtUtc: "2026-12-26T11:06:00.000Z",
      },
      path: "/mock/clips/clip-demo-pubg.mp4",
      thumbnailPath: null,
      createdAt: "2026-12-26T11:30:00.000Z",
      durationSec: 30,
      sizeBytes: 48_200_000,
    },
    {
      id: "clip-demo-mc",
      game: "minecraft",
      events: [
        { kind: "boss", offsetS: 18.2 },
        { kind: "clutch", offsetS: 23.4 },
      ],
      clipStartUtc: "2026-12-26T10:11:30.000Z",
      replay: null,
      path: "/mock/clips/clip-demo-mc.mp4",
      thumbnailPath: null,
      createdAt: "2026-12-26T10:12:00.000Z",
      durationSec: 30,
      sizeBytes: 41_300_000,
    },
  ];
  private capturing=true;
  private uploadHolds = new Set<string>();
  private clipSettings: CoreClipSettings = {
    maxStorageGb: 10,
    retentionDays: 30,
    autoTrimEvents: true,
    automatic:true,
    enabled: true,
    obsUrl: "ws://127.0.0.1:4455",
    obsPassword: "",
    hotkey: "F8",
    ffmpegPath: null,
  };
  private game: GameState = { state: "idle", sessionId: null, instanceId: null, server: null, startedAt: null, exitCode: null };

  private handlers = new Map<CoreEventName, Set<Handler<CoreEventName>>>();
  private timers = new Set<ReturnType<typeof setTimeout>>();
  private authPolls = new Map<string, number>();
  private studioRenderCancels = new Map<string, boolean>();
  private replayItems: ReplayMediaItem[] = [
    {
      id: "replay-demo-recording",
      name: "성벽 위의 결투",
      kind: "recording",
      path: "/mock/replay_recordings/wall-duel.mcpr",
      durationMs: 42000,
      recordedAtMs: Date.parse("2026-12-29T12:00:00.000Z"),
      minecraftVersion: "1.21.4",
      serverName: "Fullmoon",
      markerCount: 2,
      cameraKeyframeCount: 3,
      hasThumbnail: false,
      hasBackup: false,
      sizeBytes: 28_400_000,
      readable: true,
    },
    {
      id: "replay-demo-video",
      name: "보름달 하이라이트",
      kind: "video",
      path: "/mock/replay_videos/fullmoon-highlight.mp4",
      durationMs: 30000,
      recordedAtMs: Date.parse("2026-12-29T11:30:00.000Z"),
      minecraftVersion: null,
      serverName: null,
      markerCount: 0,
      cameraKeyframeCount: 0,
      hasThumbnail: false,
      hasBackup: false,
      sizeBytes: 22_100_000,
      readable: true,
    },
  ];
  private replayMarkers: Record<string, ReplayMarker[]> = {
    "replay-demo-recording": [
      {
        label: "보스 처치",
        timeMs: 8000,
        position: { x: 12, y: 65, z: 4, yaw: 30, pitch: 8, roll: 0 },
      },
      {
        label: "마지막 클러치",
        timeMs: 19500,
        position: { x: 18, y: 64, z: 11, yaw: 45, pitch: 10, roll: 0 },
      },
    ],
  };

  constructor() {
    const saved = loadState();
    this.accounts = (saved.accounts as Account[] | undefined) ?? SEED_ACCOUNTS;
    this.activeUuid = saved.activeUuid !== undefined ? saved.activeUuid : this.accounts[0]?.uuid ?? null;
    this.instances = ((saved.instances as Instance[] | undefined) ?? SEED_INSTANCES).map((i) => ({
      ...i,
      installing: null, // transient — never persisted mid-flight
    }));
    this.modEnabled = saved.modEnabled ?? {};
    this.modFavorite = saved.modFavorite ?? {};
    this.settings = { ...DEFAULT_SETTINGS, ...(saved.settings as Partial<Settings> | null) };
    this.loadouts = (saved.loadouts as Record<string, Loadout> | undefined) ?? {};
    this.hudConfigs = (saved.hudConfigs as Record<string, HudConfig> | undefined) ?? {};
    this.servers = (saved.servers as ServerEntry[] | undefined) ?? SERVERS;
  }

  private persist() {
    saveState({
      accounts: this.accounts,
      activeUuid: this.activeUuid,
      instances: this.instances,
      modEnabled: this.modEnabled,
      modFavorite: this.modFavorite,
      settings: this.settings,
      loadouts: this.loadouts,
      hudConfigs: this.hudConfigs,
      servers: this.servers,
    });
  }

  private emit<E extends CoreEventName>(event: E, payload: CoreEvents[E]) {
    const set = this.handlers.get(event);
    if (!set) return;
    set.forEach((cb) => (cb as Handler<E>)(payload));
  }

  on<E extends CoreEventName>(event: E, cb: Handler<E>): () => void {
    let set = this.handlers.get(event);
    if (!set) {
      set = new Set();
      this.handlers.set(event, set);
    }
    set.add(cb as Handler<CoreEventName>);
    return () => set.delete(cb as Handler<CoreEventName>);
  }

  private after(ms: number, fn: () => void) {
    const t = setTimeout(() => {
      this.timers.delete(t);
      fn();
    }, ms);
    this.timers.add(t);
  }

  /* ── auth ── */

  async auth_begin_device_code(): Promise<DeviceCodePrompt> {
    await latency();
    const code = Array.from({ length: 8 }, () => "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"[(Math.random() * 32) | 0]).join("");
    const prompt: DeviceCodePrompt = {
      session: uid(),
      userCode: `${code.slice(0, 4)}-${code.slice(4)}`,
      verificationUri: "https://microsoft.com/link",
      expiresIn: 900,
    };
    this.authPolls.set(prompt.session, 0);
    this.emit("auth://device", {
      userCode: prompt.userCode,
      verificationUri: prompt.verificationUri,
      expiresIn: prompt.expiresIn,
    });
    return prompt;
  }

  async auth_poll(session: string): Promise<AuthStatus> {
    await sleep(620);
    const polls = (this.authPolls.get(session) ?? 0) + 1;
    this.authPolls.set(session, polls);
    if (polls < 6) return { state: "pending" };
    this.authPolls.delete(session);
    const account: Account = {
      uuid: uid(),
      username: "EnderKnight",
      skinHue: 262,
      skinUrl: null,
      source: "microsoft",
      capes: [],
    };
    this.accounts.push(account);
    this.activeUuid = account.uuid;
    this.persist();
    return { state: "done", account };
  }

  async auth_login_authcode(): Promise<Account> {
    await sleep(2400); // embedded webview round-trip
    const account: Account = {
      uuid: uid(),
      username: "Vex_07",
      skinHue: 8,
      skinUrl: null,
      source: "microsoft",
      capes: ["ember-cape"],
    };
    this.accounts.push(account);
    this.activeUuid = account.uuid;
    this.persist();
    return account;
  }

  async auth_import_official(): Promise<Account[]> {
    await latency();
    const candidates: Account[] = [
      { uuid: uid(), username: "CraftMaster", skinHue: 96, skinUrl: null, source: "imported", capes: [] },
      { uuid: uid(), username: "MinnieKim", skinHue: 330, skinUrl: null, source: "imported", capes: [] },
    ];
    const added = candidates.filter((c) => !this.accounts.some((a) => a.username === c.username));
    this.accounts.push(...added);
    if (added.length > 0) this.persist();
    return added;
  }

  async auth_list(): Promise<Account[]> {
    await latency();
    return this.accounts.map((a) => ({ ...a }));
  }

  async auth_select(uuidSel: string): Promise<void> {
    await sleep(60);
    if (this.accounts.some((a) => a.uuid === uuidSel)) {
      this.activeUuid = uuidSel;
      this.persist();
    }
  }

  async auth_remove(uuidDel: string): Promise<void> {
    await sleep(80);
    this.accounts = this.accounts.filter((a) => a.uuid !== uuidDel);
    delete this.loadouts[uuidDel];
    if (this.activeUuid === uuidDel) this.activeUuid = this.accounts[0]?.uuid ?? null;
    this.persist();
  }

  async auth_refresh(uuidRef: string): Promise<Account> {
    await sleep(420);
    const found = this.accounts.find((a) => a.uuid === uuidRef);
    if (!found) throw new Error("account not found");
    return { ...found };
  }

  async auth_add_offline(username: string): Promise<Account> {
    await sleep(80);
    const name = username.trim();
    if (!/^[A-Za-z0-9_]{1,16}$/.test(name)) {
      throw new Error("a Minecraft name is 1-16 characters of letters, digits or underscore");
    }
    if (this.accounts.some((account) => account.username === name && account.source === "offline")) {
      throw new Error(`${name} is already added`);
    }

    const account: Account = {
      uuid: uid(),
      username: name,
      skinHue: 45,
      skinUrl: null,
      source: "offline",
      capes: [],
    };
    this.accounts = [...this.accounts, account];
    this.activeUuid = this.activeUuid ?? account.uuid;
    this.persist();
    return { ...account };
  }

  getActiveUuid(): string | null {
    return this.activeUuid;
  }

  /* ── versions / instances ── */

  async versions_cached(): Promise<VersionSummary[]> {
    return VERSIONS.map((v) => ({ ...v }));
  }

  async versions_manifest(): Promise<VersionSummary[]> {
    await latency();
    return VERSIONS.map((v) => ({ ...v }));
  }

  async instances_list(): Promise<Instance[]> {
    await sleep(60);
    return this.instances.map((i) => ({ ...i }));
  }

  async instance_create(spec: InstanceSpec): Promise<Instance> {
    await latency();
    const inst: Instance = {
      id: uid().slice(0, 8),
      name: spec.name,
      versionId: spec.versionId,
      loader: spec.loader,
      installed: false,
      installing: null,
      memoryMb: spec.memoryMb ?? 4096,
      iconHue: spec.iconHue ?? Math.floor(Math.random() * 360),
      createdAt: new Date().toISOString(),
      lastPlayedAt: null,
      quickPlayServer: null,
    };
    this.instances.push(inst);
    this.persist();
    return { ...inst };
  }

  async instance_update(id: string, patch: InstancePatch): Promise<Instance> {
    await sleep(70);
    const inst = this.instances.find((i) => i.id === id);
    if (!inst) throw new Error("instance not found");
    Object.assign(inst, patch);
    this.persist();
    return { ...inst };
  }

  async instance_delete(id: string): Promise<void> {
    await sleep(120);
    this.instances = this.instances.filter((i) => i.id !== id);
    delete this.modEnabled[id];
    delete this.hudConfigs[id];
    this.persist();
  }

  async instance_install(id: string): Promise<string> {
    const inst = this.instances.find((i) => i.id === id);
    if (!inst) throw new Error("instance not found");
    if (inst.installing) return id; // already running
    const taskId = `task-${id}`;
    inst.installing = { stage: "manifest", pct: 0 };

    const stages = Object.keys(STAGE_WEIGHTS) as Array<Exclude<InstallStage, "done">>;
    const stageStart: Record<string, number> = {};
    let acc = 0;
    for (const s of stages) {
      stageStart[s] = acc;
      acc += STAGE_WEIGHTS[s];
    }

    const tickMs = 120;
    const totalMs = 11_000 + Math.random() * 2_500;
    let elapsed = 0;
    let fileIdx = 0;

    const timer = setInterval(() => {
      const current = this.instances.find((i) => i.id === id);
      if (!current) {
        clearInterval(timer);
        return;
      }
      elapsed += tickMs * (0.75 + Math.random() * 0.6);
      const overall = clamp((elapsed / totalMs) * 100, 0, 100);

      let stage: Exclude<InstallStage, "done"> = "mods";
      for (const s of stages) {
        if (overall >= stageStart[s]) stage = s;
      }
      current.installing = { stage, pct: overall };
      this.emit("install://stage", { instanceId: id, stage, pct: overall });

      // file-level download events during the heavy stages
      const files = STAGE_FILES[stage];
      if (Math.random() < 0.8) {
        const file = files[fileIdx % files.length];
        fileIdx += 1;
        const done = clamp(elapsed / totalMs, 0.02, 1);
        this.emit("download://progress", {
          taskId,
          file,
          done,
          total: 1,
          bytesPerSec: (6 + Math.random() * 20) * 1_048_576,
        });
      }

      if (overall >= 100) {
        clearInterval(timer);
        current.installed = true;
        current.installing = null;
        // freshly installed instances get the full bundle enabled
        this.modEnabled[id] = Object.fromEntries(
          MOD_CATALOG.mods.map((m) => [m.id, m.defaultEnabled !== false]),
        );
        this.emit("install://stage", { instanceId: id, stage: "done", pct: 100 });
        this.persist();
      }
    }, tickMs);
    this.timers.add(timer as unknown as ReturnType<typeof setTimeout>);
    return taskId;
  }

  /* ── mods ── */

  async mods_available(): Promise<ModCatalog> {
    await latency();
    return MOD_CATALOG;
  }

  async mods_list(instanceId: string): Promise<InstalledMod[]> {
    await sleep(70);
    const enabledMap = this.modEnabled[instanceId] ?? {};
    const favMap = this.modFavorite[instanceId] ?? {};
    const modded = this.instances.find((i) => i.id === instanceId)?.loader === "fabric";
    return MOD_CATALOG.mods.map((m) => {
      const on = enabledMap[m.id] ?? m.defaultEnabled !== false;
      return {
        ...m,
        compatible: m.compatible && modded,
        enabled: modded && on,
        favorite: favMap[m.id] ?? false,
        installed: modded && on,
        file: modded && on ? `${m.id}-${m.version}.jar` : undefined,
      };
    });
  }

  async mod_toggle(instanceId: string, modId: string, enabled: boolean): Promise<void> {
    await sleep(60);
    if (!this.modEnabled[instanceId]) this.modEnabled[instanceId] = {};
    this.modEnabled[instanceId][modId] = enabled;
    this.persist();
  }

  async mod_favorite(instanceId: string, modId: string, favorite: boolean): Promise<void> {
    await sleep(40);
    if (!this.modFavorite[instanceId]) this.modFavorite[instanceId] = {};
    this.modFavorite[instanceId][modId] = favorite;
    this.persist();
  }

  private shaderReady: Record<string, boolean> = {};
  private shaderOn: Record<string, boolean> = {};

  private shaderStatusOf(instanceId: string): ShaderStatus {
    const enabledMap = this.modEnabled[instanceId] ?? {};
    const irisOn = enabledMap.iris === true;
    const sodiumOn = enabledMap.sodium !== false;
    const pack = this.shaderReady[instanceId] ?? false;
    const ready = irisOn && sodiumOn && pack;
    const enabled = ready && (this.shaderOn[instanceId] ?? false);
    return {
      ready,
      enabled,
      packFile: pack ? "ComplementaryReimagined_r5.8.1.zip" : null,
      packName: pack ? "Complementary Reimagined" : null,
      iris: irisOn,
      sodium: sodiumOn,
    };
  }

  async shaders_status(instanceId: string): Promise<ShaderStatus> {
    await sleep(40);
    return this.shaderStatusOf(instanceId);
  }

  async shaders_install(instanceId: string): Promise<ShaderStatus> {
    await sleep(180);
    const inst = this.instances.find((i) => i.id === instanceId);
    if (!inst) throw new Error(`instance ${instanceId} not found`);
    if (inst.loader !== "fabric") throw new Error("shaders need a Fabric instance — pick or create one first");
    this.shaderReady[instanceId] = true;
    this.shaderOn[instanceId] = true;
    if (!this.modEnabled[instanceId]) this.modEnabled[instanceId] = {};
    this.modEnabled[instanceId].iris = true;
    this.modEnabled[instanceId].sodium = true;
    this.persist();
    return this.shaderStatusOf(instanceId);
  }

  async shaders_set_enabled(instanceId: string, enabled: boolean): Promise<ShaderStatus> {
    await sleep(60);
    if (!this.shaderReady[instanceId]) throw new Error("no shader pack is installed — install shaders first");
    this.shaderOn[instanceId] = enabled;
    this.persist();
    return this.shaderStatusOf(instanceId);
  }

  /* ── launch ── */

  async launch(instanceId: string, opts?: LaunchOpts): Promise<string> {
    const inst = this.instances.find((i) => i.id === instanceId);
    if (!inst || !inst.installed) throw new Error("instance not installed");
    if (this.game.state === "running" || this.game.state === "starting") return this.game.sessionId!;
    await sleep(300);

    const sessionId = uid();
    this.game = {
      state: "starting",
      sessionId,
      instanceId,
      server: opts?.server ?? null,
      startedAt: Date.now(),
      exitCode: null,
    };
    this.emit("game://state", { sessionId, state: "starting" });

    // stream the boot log, then flip to running
    const script = bootScript(inst.versionId, opts?.server ?? null);
    let t = 0;
    script.forEach((line) => {
      t += line.delay;
      this.after(t, () => {
        const text = composed(line);
        this.emit("game://log", { sessionId, level: levelOf(text), line: text });
      });
    });
    this.after(t + 350, () => {
      if (this.game.sessionId !== sessionId) return;
      this.game = { ...this.game, state: "running" };
      this.emit("game://state", { sessionId, state: "running" });
      inst.lastPlayedAt = new Date().toISOString();
      this.persist();
      // ambient chatter while "in game"
      let n = 0;
      const ambient = setInterval(() => {
        if (this.game.sessionId !== sessionId || this.game.state !== "running") {
          clearInterval(ambient);
          return;
        }
        const text = composed(AMBIENT_LOGS[n % AMBIENT_LOGS.length]);
        n += 1;
        this.emit("game://log", { sessionId, level: levelOf(text), line: text });
      }, 3400);
      this.timers.add(ambient as unknown as ReturnType<typeof setTimeout>);
    });
    return sessionId;
  }

  async launch_quickplay(instanceId: string, server: string): Promise<string> {
    return this.launch(instanceId, { server });
  }

  async game_kill(sessionId: string): Promise<void> {
    if (this.game.sessionId !== sessionId) return;
    // the real core kills the child and reports it on game://state; it prints no line of its own
    this.after(500, () => {
      this.game = { ...this.game, state: "closed", exitCode: 0 };
      this.emit("game://state", { sessionId, state: "closed", exitCode: 0 });
    });
  }

  async game_status(): Promise<GameState> {
    return { ...this.game };
  }

  async game_log(): Promise<{ sessionId: string; level: LogLevel; line: string }[]> {
    return [];
  }

  /* ── cosmetics / hud ── */

  async cosmetics_catalog(): Promise<Cosmetic[]> {
    await latency();
    return COSMETICS.map((c) => ({ ...c }));
  }

  async cosmetics_equipped(uuid: string): Promise<Loadout> {
    await sleep(60);
    return { ...(this.loadouts[uuid] ?? DEFAULT_LOADOUT) };
  }

  async cosmetics_equip(uuid: string, slot: CosmeticSlot, itemId: string | null): Promise<void> {
    await sleep(70);
    this.loadouts[uuid] = { ...(this.loadouts[uuid] ?? DEFAULT_LOADOUT), [slot]: itemId };
    this.persist();
  }

  /* Merged onto the default per element, as `hud.rs::read` does — the file on the other side is
     written by the mod too, and a layout saved by an older launcher is exactly the case the real
     core survives by merging rather than replacing. */
  async hud_get(instanceId: string): Promise<HudConfig> {
    await sleep(60);
    return mergeHud(this.hudConfigs[instanceId]);
  }

  async hud_set(instanceId: string, cfg: HudConfig): Promise<void> {
    await sleep(70);
    this.hudConfigs[instanceId] = mergeHud(cfg);
    this.persist();
  }

  async hud_reset(instanceId: string): Promise<HudConfig> {
    await sleep(70);
    delete this.hudConfigs[instanceId];
    this.persist();
    return mergeHud(undefined);
  }

  /* ── settings ── */

  async settings_get(): Promise<Settings> {
    await sleep(50);
    return { ...this.settings };
  }

  async settings_set(patch: Partial<Settings>): Promise<Settings> {
    await sleep(70);
    this.settings = { ...this.settings, ...patch };
    this.persist();
    return { ...this.settings };
  }

  async java_detect(): Promise<JavaRuntime[]> {
    await sleep(700); // scanning PATH / registry
    return JAVA_RUNTIMES.map((j) => ({ ...j }));
  }

  async system_memory_mb(): Promise<number> {
    return 16384; // a plausible laptop, so the slider's ceiling copy has something to say
  }

  /* ── home ── */

  async news_feed(): Promise<NewsItem[]> {
    await latency();
    return NEWS.map((n) => ({ ...n }));
  }

  async economy_wallet(): Promise<WalletInfo> {
    await latency();
    return { ...WALLET };
  }

  async economy_transactions(): Promise<WalletTx[]> {
    await latency();
    return TXS.map((t) => ({ ...t }));
  }

  async servers_list(): Promise<ServerEntry[]> {
    await sleep(120);
    return this.servers.map((s) => ({ ...s }));
  }

  /* The browser build cannot open a TCP socket, so this is the one place the
     mock has to invent — it says so by reporting every server as unreachable
     rather than by making up a plausible player count. */
  async servers_ping(addresses: string[]): Promise<Record<string, ServerStatus>> {
    await sleep(200);
    // The capture rig (scripts/systemshot.mjs) photographs the live state too; it sets this key
    // with the answer to report. Nothing else sets it, so a player's browser build never sees it.
    const rig = rigPing();
    if (rig) {
      return Object.fromEntries(addresses.map((a) => [a, { online: true, motd: "", version: "", ...rig }]));
    }
    return Object.fromEntries(
      addresses.map((a) => [
        a,
        {
          online: false,
          motd: "",
          players: 0,
          maxPlayers: 0,
          pingMs: 0,
          version: "",
          error: "no socket in the browser build",
        },
      ]),
    );
  }

  async servers_save(list: ServerEntry[]): Promise<void> {
    await sleep(70);
    this.servers = list.map((s) => ({ ...s }));
    this.persist();
  }

  /* ── clips: a browser cannot drive OBS, so this mock keeps the shape and
     says the buffer is running; it never writes a file ── */

  async clips_pin(id: string, pinned: boolean): Promise<Clip> {
    const clip = this.clips.find((clip) => clip.id === id);
    if (!clip) throw "failed";
    clip.pinned = pinned;
    return { ...clip };
  }
  async clips_upload_holds(ids: string[]): Promise<void> { this.uploadHolds = new Set(ids); }
  async clips_storage_stats(): Promise<ClipStorageStats> {
    return {
      usedBytes: this.clips.reduce((sum, c) => sum + c.sizeBytes, 0),
      maxStorageBytes: this.clipSettings.maxStorageGb * 1_000_000_000,
      protectedBytes: this.clips.filter((c) => c.pinned || this.uploadHolds.has(c.id)).reduce((sum, c) => sum + c.sizeBytes, 0),
      clipCount: this.clips.length,
    };
  }
  async clips_cleanup(): Promise<ClipCleanupResult> {
    let used = (await this.clips_storage_stats()).usedBytes;
    let freedBytes = 0, deletedCount = 0;
    for (const c of [...this.clips].sort((a, b) => a.createdAt.localeCompare(b.createdAt))) {
      if (c.pinned || this.uploadHolds.has(c.id)) continue;
      if (Date.now() - Date.parse(c.createdAt) <= this.clipSettings.retentionDays * 86400000 && used <= this.clipSettings.maxStorageGb * 1e9) continue;
      this.clips = this.clips.filter((clip) => clip.id !== c.id);
      used -= c.sizeBytes; freedBytes += c.sizeBytes; deletedCount++;
    }
    return { deletedCount, freedBytes, stats: await this.clips_storage_stats() };
  }
  async clips_extract_event_clips(_id: string): Promise<Clip[]> {
    // A browser cannot run ffmpeg: never fabricate a successful extraction.
    throw "failed";
  }
  async clips_list(): Promise<Clip[]> {
    await sleep(60);
    return this.clips.map((c) => ({ ...c }));
  }

  async clips_status(): Promise<ClipStatus> {
    await sleep(40);
    return {
      obs: "connected",
      replayBufferActive: this.capturing && this.clipSettings.enabled,
      hotkeyRegistered: this.clipSettings.enabled,
      message: null,
    };
  }

  async clips_save(): Promise<Clip> {
    await sleep(320);
    const end = Date.now();
    const clip: Clip = {
      id: uid(),
      game: "pubg",
      events: [
        { kind: "kill", offsetS: 26.4 },
        { kind: "knock", offsetS: 27.2 },
      ],
      clipStartUtc: new Date(end - 30_000).toISOString(),
      replay: {
        map: "Taego",
        gameMode: "squad-fpp",
        kills: 2,
        rank: 4,
        totalPlayers: 64,
        matchId: null,
        startedAtUtc: null,
      },
      path: `/mock/clips/${end}.mp4`,
      thumbnailPath: null,
      createdAt: new Date(end).toISOString(),
      durationSec: 30,
      sizeBytes: 42_000_000,
    };
    this.clips = [clip, ...this.clips];
    this.emit("clips://saved", clip);
    return { ...clip };
  }

  async clips_replay_start(): Promise<ClipStatus> {
    this.capturing=true;
    await sleep(80);
    return this.clips_status();
  }

  async clips_replay_stop(): Promise<ClipStatus> {
    this.capturing=false;
    await sleep(80);
    return this.clips_status();
  }

  async clips_delete(id: string): Promise<void> {
    await sleep(60);
    if (this.clips.some((c) => c.id === id && c.pinned) || this.uploadHolds.has(id)) throw "busy";
    this.clips = this.clips.filter((c) => c.id !== id);
  }

  async clips_reveal(id: string): Promise<void> {
    void id;
    await sleep(30);
  }

  async clips_open(id: string): Promise<void> {
    void id;
    await sleep(30);
  }

  async clips_settings_get(): Promise<ClipSettings> {
    await sleep(30);
    return clipSettingsView(this.clipSettings);
  }

  async clips_settings_set(patch: Partial<ClipSettings>): Promise<ClipSettings> {
    await sleep(40);
    const next = { ...this.clipSettings, ...patch };
    if (!Number.isFinite(next.maxStorageGb) || next.maxStorageGb < 0.1 || next.maxStorageGb > 10000 || !Number.isInteger(next.retentionDays) || next.retentionDays < 1 || next.retentionDays > 36500) throw "failed";
    this.clipSettings = next;
    await this.clips_cleanup();
    return clipSettingsView(this.clipSettings);
  }

  /* no filesystem in the browser build, so the mock never invents a thumbnail */
  async clips_thumbnail(id: string): Promise<string | null> {
    void id;
    await sleep(20);
    return null;
  }

  /* ── studio: browser-safe persistence, demo media and honest simulated renders ── */

  /** The map holds legacy bare project objects and new `.fmproj` strings
   *  side-by-side so upgrading does not orphan existing browser projects. */
  private studioProjectMap(): Record<string, unknown> {
    if (typeof localStorage === "undefined") return {};
    const raw = localStorage.getItem("pinion.studio.projects.v1");
    if (!raw) return {};
    const parsed = JSON.parse(raw) as unknown;
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      throw new Error("studio project store is corrupt");
    }
    return parsed as Record<string, unknown>;
  }

  private decodeStudioProject(value: unknown): StudioProject | null {
    const decoded = typeof value === "string" ? decodeProjectFile(value) : decodeProjectValue(value);
    return decoded.ok ? decoded.project : null;
  }

  private writeStudioProjects(map: Record<string, unknown>) {
    if (typeof localStorage === "undefined") return;
    // Let quota/storage errors reject the caller instead of clearing recovery
    // after a save that never reached storage.
    localStorage.setItem("pinion.studio.projects.v1", JSON.stringify(map));
  }

  private studioSummary(project: StudioProject): StudioProjectSummary {
    const clipCount = project.tracks.reduce((n, t) => n + t.clips.length, 0);
    return {
      id: project.id,
      name: project.name,
      updatedAt: project.updatedAt,
      sourceClipId: project.sourceClipId,
      trackCount: project.tracks.length,
      clipCount,
      sizeBytes: new Blob([JSON.stringify(project)]).size,
    };
  }

  /* R5 UI stress hook: `localStorage["pinion.mock.replay-stress"] = "400"`
     expands the library with derived cards so headless Chromium can measure
     large-library interaction. Without the flag the library is unchanged. */
  private replayLibrary(): ReplayMediaItem[] {
    if (typeof localStorage === "undefined") return this.replayItems;
    const raw = Number(localStorage.getItem("pinion.mock.replay-stress") ?? "0");
    const count = Number.isFinite(raw) ? Math.min(500, Math.max(0, Math.floor(raw))) : 0;
    if (count <= 0 || this.replayItems.length === 0) return this.replayItems;
    const expanded: ReplayMediaItem[] = [];
    for (let index = 0; index < count; index += 1) {
      const source = this.replayItems[index % this.replayItems.length];
      expanded.push({
        ...source,
        id: `${source.id}-stress-${index}`,
        name: `${source.name} ${String(index + 1).padStart(3, "0")}`,
      });
    }
    return expanded;
  }

  async replaymod_list(): Promise<ReplayMediaItem[]> {
    await sleep(20);
    return [...this.replayLibrary()]
      .sort((a, b) => (b.recordedAtMs ?? 0) - (a.recordedAtMs ?? 0))
      .map((item) => ({ ...item }));
  }

  private replayItem(id: string): ReplayMediaItem {
    const item = this.replayItems.find((candidate) => candidate.id === id);
    if (item) return item;
    const stress = /^(.*)-stress-(\d+)$/.exec(id);
    const source = stress ? this.replayItems.find((candidate) => candidate.id === stress[1]) : undefined;
    if (source && stress) {
      const index = Number(stress[2]);
      return {
        ...source,
        id,
        name: `${source.name} ${String(index + 1).padStart(3, "0")}`,
      };
    }
    throw new Error(`replay ${id} not found`);
  }

  private replayMarkersFor(id: string): ReplayMarker[] {
    const direct = this.replayMarkers[id];
    if (direct) {
      return direct.map((marker) => ({
        ...marker,
        position: marker.position ? { ...marker.position } : null,
      }));
    }
    const stress = /^(.*)-stress-\d+$/.exec(id);
    const source = stress ? this.replayMarkers[stress[1]] : undefined;
    return (source ?? []).map((marker) => ({
      ...marker,
      position: marker.position ? { ...marker.position } : null,
    }));
  }

  async replaymod_inspect(id: string): Promise<ReplayInspection> {
    await sleep(20);
    const item = this.replayItem(id);
    const markers = this.replayMarkersFor(id);
    return {
      item: { ...item },
      metadata:
        item.kind === "recording"
          ? {
              singleplayer: false,
              serverName: item.serverName,
              durationMs: item.durationMs ?? 0,
              recordedAtMs: item.recordedAtMs,
              minecraftVersion: item.minecraftVersion,
              fileFormatVersion: 14,
              protocol: 769,
            }
          : null,
      markers,
      cameraPaths:
        item.kind === "recording" && item.cameraKeyframeCount > 0
          ? [
              {
                timeline: "main",
                keyframeCount: item.cameraKeyframeCount,
                startMs: 0,
                endMs: item.durationMs,
              },
            ]
          : [],
      thumbnailDataUrl: null,
    };
  }

  async replaymod_thumbnail(_id: string): Promise<string | null> {
    await sleep(10);
    return null;
  }

  async replaymod_apply_preset(req: ReplayPresetRequest): Promise<ReplayEditResult> {
    await sleep(25);
    const item = this.replayItem(req.id);
    if (item.kind !== "recording" || !item.readable) {
      throw new Error("only readable ReplayMod recordings can receive camera presets");
    }
    if (req.startMs != null && req.endMs != null && req.endMs <= req.startMs) {
      throw new Error("camera range is empty");
    }
    const counts: Record<ReplayCameraPreset, number> = {
      orbit: 7,
      follow: 5,
      "cinematic-pan": 4,
      "dramatic-zoom": 4,
    };
    const cameraKeyframes = counts[req.preset];
    item.cameraKeyframeCount = cameraKeyframes;
    item.hasBackup = true;
    return {
      id: item.id,
      backupPath: `${item.path}.bak`,
      markersAdded: 0,
      preset: req.preset,
      cameraKeyframes,
    };
  }

  async replaymod_inject_highlights(req: ReplayHighlightRequest): Promise<ReplayEditResult> {
    await sleep(25);
    const item = this.replayItem(req.id);
    if (item.kind !== "recording" || !item.readable) {
      throw new Error("only readable ReplayMod recordings can receive markers");
    }
    if (req.highlights.length > 1000) throw new Error("too many highlight events");
    const existing = this.replayMarkersFor(item.id);
    const baseMs = Math.max(0, req.clipOffsetMs ?? 0);
    const fallback = existing.find((marker) => marker.position)?.position ?? {
      x: 0,
      y: 64,
      z: 0,
      yaw: 0,
      pitch: 0,
      roll: 0,
    };
    let added = 0;
    for (const highlight of req.highlights) {
      if (!Number.isFinite(highlight.offsetS)) throw new Error("highlight offset is not finite");
      const rawMs = Math.round(baseMs + Math.max(0, highlight.offsetS) * 1000);
      const timeMs = item.durationMs && item.durationMs > 0 ? Math.min(item.durationMs, rawMs) : rawMs;
      const kind = highlight.kind.trim().toLowerCase().replace(/[^a-z0-9_-]/g, "") || "highlight";
      const label = highlight.label?.trim() || `Fullmoon · ${kind}`;
      if (existing.some((marker) => marker.timeMs === timeMs && marker.label === label)) continue;
      existing.push({
        label,
        timeMs,
        position: highlight.position ? { ...highlight.position } : { ...fallback },
      });
      added += 1;
    }
    this.replayMarkers[item.id] = existing;
    item.markerCount = existing.length;
    return {
      id: item.id,
      backupPath: added > 0 ? `${item.path}.bak` : null,
      markersAdded: added,
      preset: null,
      cameraKeyframes: item.cameraKeyframeCount,
    };
  }

  async replaymod_send_to_studio(req: ReplayStudioRequest): Promise<ReplayStudioHandoff> {
    await sleep(25);
    const item = this.replayItem(req.id);
    const markers: StudioMarker[] = this.replayMarkersFor(item.id).map((marker, index) => ({
      id: `${item.id}-mock-marker-${index}`,
      time: marker.timeMs / 1000,
      label: marker.label,
      kind: marker.label.startsWith("Fullmoon · ")
        ? marker.label.slice("Fullmoon · ".length)
        : "replay",
    }));
    const mediaBin =
      item.kind === "video"
        ? {
            assets: [
              {
                id: `replay-${item.id}`,
                name: `${item.name}.mp4`,
                kind: "video" as const,
                path: item.path,
                sourceClipId: null,
                durationSec: (item.durationMs ?? 0) / 1000,
                width: 1920,
                height: 1080,
                fps: 60,
                hasAudio: true,
                channels: 2,
                sizeBytes: item.sizeBytes,
                missing: false,
              },
            ],
            rejected: [],
          }
        : { assets: [], rejected: [] };
    return { item: { ...item }, mediaBin, markers };
  }

  async replaymod_restore_camera(id: string): Promise<ReplayEditResult> {
    await sleep(25);
    const item = this.replayItem(id);
    if (item.kind !== "recording" || !item.readable) {
      throw new Error("only readable ReplayMod recordings can restore the original camera");
    }
    if (!item.hasBackup) {
      throw new Error("no original camera backup is available");
    }
    item.cameraKeyframeCount = 0;
    return {
      id: item.id,
      backupPath: `${item.path}.bak`,
      markersAdded: 0,
      preset: null,
      cameraKeyframes: 0,
    };
  }

  async replaymod_reveal(_id?: string | null): Promise<void> {
    await sleep(10);
  }

  /* R3 optional in-game ReplayMod bridge. The mock behaves as if ReplayMod is
     installed and the mod spooled two highlights plus one preset request. */
  async replaymod_bridge_status(): Promise<ReplayBridgeSnapshot> {
    await sleep(15);
    const base = this.replayItems[0]?.recordedAtMs ?? Date.parse("2026-12-29T12:00:00.000Z");
    if (typeof localStorage !== "undefined" && localStorage.getItem("pinion.mock.replay-bridge") === "off") {
      return {
        active: false,
        protocol: null,
        replaymodVersion: null,
        modVersion: null,
        markerApi: false,
        updatedAtMs: null,
        events: [],
        discarded: 0,
      };
    }
    return {
      active: true,
      protocol: 1,
      replaymodVersion: "2.6.11",
      modVersion: "1.0.0",
      markerApi: true,
      updatedAtMs: base + 9000,
      discarded: 0,
      events: [
        { protocol: 1, seq: 1, type: "bridge_ready", atMs: base, replaymodVersion: "2.6.11" },
        { protocol: 1, seq: 2, type: "highlight", atMs: base + 4000, offsetMs: 4000, kind: "kill", label: "결투 시작" },
        { protocol: 1, seq: 3, type: "preset_request", atMs: base + 5000, offsetMs: 5000, preset: "follow", startMs: 1000, endMs: 11000 },
        { protocol: 1, seq: 4, type: "highlight", atMs: base + 9000, offsetMs: 9000, kind: "manual", label: "마지막 일격" },
      ],
    };
  }

  async replaymod_bridge_apply(id: string): Promise<ReplayBridgeApplyResult> {
    await sleep(25);
    const item = this.replayItem(id);
    if (item.kind !== "recording" || !item.readable) {
      throw new Error("only readable ReplayMod recordings can apply bridge events");
    }
    const snapshot = await this.replaymod_bridge_status();
    const highlights = snapshot.events.filter(
      (event) => event.type === "highlight" && typeof event.label === "string" && event.label.length > 0,
    );
    const presetEvent = [...snapshot.events].reverse().find((event) => event.type === "preset_request");
    const existing = this.replayMarkers[item.id] ?? (this.replayMarkers[item.id] = []);
    let added = 0;
    for (const event of highlights) {
      const label = event.label as string;
      if (existing.some((marker) => marker.label === label)) continue;
      existing.push({ label, timeMs: event.offsetMs ?? 0, position: null });
      added++;
    }
    if (added > 0) item.markerCount = existing.length;
    const preset = presetEvent?.preset ?? null;
    if (preset) item.cameraKeyframeCount = Math.max(item.cameraKeyframeCount, 5);
    return {
      id: item.id,
      bridgeActive: snapshot.active,
      highlightsRequested: highlights.length,
      highlightsAdded: added,
      preset,
      cameraKeyframes: item.cameraKeyframeCount,
      backupPath: added > 0 || preset ? `${item.path}.bak` : null,
    };
  }

  async studio_project_save(project: StudioProject): Promise<StudioProjectSummary> {
    await sleep(30);
    const encoded = encodeProjectFile(project);
    const decoded = decodeProjectFile(encoded);
    if (!decoded.ok) throw new Error(`invalid project (${decoded.code}): ${decoded.message}`);
    const copy = decoded.project;
    const map = this.studioProjectMap();
    map[copy.id] = encoded;
    this.writeStudioProjects(map);
    return this.studioSummary(copy);
  }

  async studio_project_list(): Promise<StudioProjectSummary[]> {
    await sleep(20);
    return Object.values(this.studioProjectMap())
      .map((raw) => this.decodeStudioProject(raw))
      .filter((project): project is StudioProject => project !== null)
      .map((project) => this.studioSummary(project))
      .sort((a, b) => {
        /* Match the Rust list: order by parsed instants so mixed UTC offsets
         * or variable fractional digits cannot reorder the project list. */
        const at = Date.parse(a.updatedAt);
        const bt = Date.parse(b.updatedAt);
        if (Number.isFinite(at) && Number.isFinite(bt)) return bt - at;
        return b.updatedAt.localeCompare(a.updatedAt);
      });
  }

  async studio_project_load(id: string): Promise<StudioProject> {
    await sleep(20);
    const map = this.studioProjectMap();
    if (!(id in map)) throw new Error(`project ${id} not found`);
    const stored = map[id];
    const decoded = typeof stored === "string" ? decodeProjectFile(stored) : decodeProjectValue(stored);
    if (!decoded.ok) {
      throw new Error(`project ${id} is corrupt (${decoded.code}): ${decoded.message}`);
    }
    return decoded.project;
  }

  async studio_project_delete(id: string): Promise<void> {
    await sleep(15);
    const map = this.studioProjectMap();
    delete map[id];
    this.writeStudioProjects(map);
  }

  async studio_recovery_save(project: StudioProject): Promise<void> {
    if (typeof localStorage === "undefined") return;
    const snapshot = snapshotProjectForRecovery(project);
    localStorage.setItem("pinion.studio.recovery.v1", encodeProjectFile(snapshot));
  }

  async studio_recovery_load(): Promise<StudioProject | null> {
    if (typeof localStorage === "undefined") return null;
    const raw = localStorage.getItem("pinion.studio.recovery.v1");
    if (!raw) return null;
    const decoded = decodeProjectFile(raw);
    return decoded.ok ? decoded.project : null;
  }

  async studio_recovery_clear(): Promise<void> {
    if (typeof localStorage !== "undefined") localStorage.removeItem("pinion.studio.recovery.v1");
  }

  async studio_media_import(paths: string[]): Promise<StudioMediaImportResult> {
    await sleep(30);
    const result: StudioMediaImportResult = { assets: [], rejected: [] };
    for (const raw of paths) {
      const path = raw.trim();
      if (!path) continue;
      const name = path.split(/[\\/]/).pop() || path;
      const kind = assetKindForMime(name);
      if (!kind) {
        result.rejected.push({ name, path, reason: "unsupported" });
        continue;
      }
      result.assets.push({
        id: uid(),
        name,
        kind,
        path,
        durationSec: kind === "image" ? 5 : 12,
        width: kind === "audio" ? 0 : 1920,
        height: kind === "audio" ? 0 : 1080,
        fps: kind === "image" ? 0 : 30,
        hasAudio: kind !== "image",
        sizeBytes: 0,
      });
    }
    return result;
  }

  async studio_media_preview(asset: StudioAsset): Promise<string> {
    return asset.url ?? asset.path;
  }

  async studio_proxy(asset: StudioAsset, height: 480 | 720): Promise<StudioProxy> {
    await sleep(10);
    return { path: asset.path, url: asset.url, height, cached: true };
  }

  async studio_peaks(asset: StudioAsset): Promise<StudioPeaks> {
    await sleep(12);
    const duration = Math.max(1, asset.durationSec || 12);
    const decoded = await decodedAudioPeaks(asset.url);
    if (decoded) {
      return {
        assetId: asset.id,
        durationSec: duration,
        sampleRate: 8000,
        buckets: decoded.buckets,
        peak: decoded.peak,
        channels: asset.channels && asset.channels > 0 ? asset.channels : decoded.channels,
        cached: true,
      };
    }
    const buckets = Array.from({ length: 160 }, (_, i) => {
      const a = Math.abs(Math.sin(i * 0.37 + asset.name.length)) * 0.62;
      const b = Math.abs(Math.sin(i * 0.11 + 1.7)) * 0.28;
      const envelope = Math.sin((i / 159) * Math.PI * 0.9 + 0.12);
      return Math.min(1, (a + b + 0.08) * Math.max(0.18, envelope));
    });
    const peak = Math.max(...buckets);
    return {
      assetId: asset.id,
      durationSec: duration,
      sampleRate: 8000,
      buckets,
      peak,
      channels: asset.channels ?? 0,
      cached: true,
    };
  }

  async studio_frame(asset: StudioAsset, atSec: number, width: number): Promise<string | null> {
    const hue = [...asset.id].reduce((n, c) => (n * 31 + c.charCodeAt(0)) % 360, 0);
    const tone = asset.kind === "audio" ? 154 : asset.kind === "image" ? 42 : hue;
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${Math.max(64, width)}" height="90" viewBox="0 0 320 180"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop stop-color="hsl(${tone} 38% 38%)"/><stop offset="1" stop-color="hsl(${tone + 24} 34% 15%)"/></linearGradient></defs><rect width="320" height="180" fill="url(#g)"/><circle cx="${120 + ((atSec * 17) % 80)}" cy="72" r="46" fill="rgba(255,255,255,.12)"/><path d="M0 142 Q90 112 180 142 T320 136 V180 H0Z" fill="rgba(5,8,22,.4)"/></svg>`;
    return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  }

  async studio_render(
    req: StudioRenderRequest,
    progress: (pct: number) => void,
    _destination?: string | null,
    renderId?: string,
  ): Promise<StudioRenderResult> {
    const cancelId = renderId?.trim() || `mock-${uid()}`;
    this.studioRenderCancels.set(cancelId, false);
    try {
      for (let i = 1; i <= 5; i++) {
        await sleep(110);
        if (this.studioRenderCancels.get(cancelId)) throw new Error("render cancelled");
        progress(i * 20);
      }
      if (this.studioRenderCancels.get(cancelId)) throw new Error("render cancelled");
      let duration = 0;
      for (const track of req.project.tracks) {
        for (const clip of track.clips) duration = Math.max(duration, clip.start + clip.duration);
      }
      duration = Math.max(duration, 1);
      const destination = req.destination;
      let clip: StudioRenderResult["clip"] = null;
      if (!destination) {
        const id = `studio-${uid()}`;
        clip = {
          id,
          game: "minecraft",
          path: `/mock/studio/${id}.mp4`,
          thumbnailPath: null,
          createdAt: new Date().toISOString(),
          durationSec: duration,
          sizeBytes: Math.round(duration * req.bitrateKbps * 125),
        };
        this.clips = [clip, ...this.clips];
        this.emit("clips://saved", clip as Clip);
      }
      return {
        projectId: req.project.id,
        clip,
        outputPath: destination ?? clip?.path ?? null,
        sizeBytes: clip?.sizeBytes ?? Math.round(duration * req.bitrateKbps * 125),
        durationSec: duration,
        width: req.width,
        height: req.height,
        fps: req.fps,
        codec: req.codec,
        encoder: "browser-demo",
        gpu: false,
        passes: req.capMb ? 2 : 1,
        filterGraphPath: "",
        audioTrim: 1,
        simulated: true,
      };
    } finally {
      this.studioRenderCancels.delete(cancelId);
    }
  }

  async studio_render_cancel(renderId: string): Promise<void> {
    const id = renderId.trim();
    if (this.studioRenderCancels.has(id)) this.studioRenderCancels.set(id, true);
  }

  /* The browser demo has no FFmpeg AAC encoder, so it cannot measure codec
   * reconstruction overshoot on its own. The preview still consumes the trim
   * through the same `studio_preview_trim` call as Tauri; a deterministic
   * harness can seed a real FFmpeg-measured trim in localStorage
   * (`pinion.studio.previewTrim`) to exercise the post-limiter gain path.
   * Without a seed the demo stays at unity. */
  async studio_preview_trim(req: StudioPreviewTrimRequest): Promise<StudioPreviewTrimResult> {
    await sleep(20);
    const soloAny = req.project.tracks.some((track) => track.solo);
    const hasAudio = req.project.tracks.some(
      (track) =>
        !track.muted &&
        (!soloAny || track.solo) &&
        track.clips.some((clip) => {
          if (clip.volume <= 0.0001 || clip.kind === "text" || clip.kind === "sticker") return false;
          if (clip.kind === "audio") return true;
          return req.project.assets.find((asset) => asset.id === clip.assetId)?.hasAudio === true;
        }),
    );
    let seeded = Number.NaN;
    try {
      const raw = localStorage.getItem("pinion.studio.previewTrim");
      seeded = raw === null || raw.trim() === "" ? Number.NaN : Number(raw);
    } catch {
      /* storage unavailable */
    }
    const audioTrim = Number.isFinite(seeded) ? clamp(seeded, 0.25, 1) : 1;
    return {
      audioTrim,
      capped: req.capped,
      hasAudio,
      probed: Number.isFinite(seeded) && hasAudio,
      simulated: true,
    };
  }
}
