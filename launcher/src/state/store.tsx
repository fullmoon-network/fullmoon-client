/* ─────────────────────────────────────────────────────────────
   store.tsx — app state over the core contract.

   The store owns NOTHING the core owns. It hydrates from core
   commands, mirrors core events, and exposes intent-level actions
   to the views. Views stay pure (PLAN §5).
   ───────────────────────────────────────────────────────────── */

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { core, errText, getActiveAccountUuid } from "../core/client";
import type {
  Account,
  Cosmetic,
  GameState,
  Instance,
  InstanceSpec,
  JavaRuntime,
  Loadout,
  LogLevel,
  ModCatalog,
  NewsItem,
  ServerEntry,
  ServerStatus,
  Settings,
  VersionSummary,
  WalletInfo,
  WalletTx,
} from "../core/bindings";
import { useT } from "../i18n";

/** A short two-tone chime for a detected PUBG moment. WebAudio only, made on
 *  demand and silently skipped where audio is unavailable. */
function momentChime(kind: string) {
  try {
    const Ctor =
      window.AudioContext ??
      (window as unknown as { webkitAudioContext?: typeof AudioContext })
        .webkitAudioContext;
    if (!Ctor) return;
    const ctx = new Ctor();
    if (ctx.state === "suspended") void ctx.resume().catch(() => {});
    const notes =
      kind === "chicken_dinner"
        ? [523.25, 659.25, 783.99]
        : kind === "kill" || kind === "headshot"
          ? [659.25, 880]
          : [392, 523.25];
    notes.forEach((hz, i) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = "sine";
      osc.frequency.value = hz;
      const at = ctx.currentTime + i * 0.09;
      gain.gain.setValueAtTime(0.0001, at);
      gain.gain.exponentialRampToValueAtTime(0.045, at + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.0001, at + 0.22);
      osc.connect(gain).connect(ctx.destination);
      osc.start(at);
      osc.stop(at + 0.24);
    });
    window.setTimeout(() => void ctx.close().catch(() => {}), 1200);
  } catch {
    /* the toast still shows */
  }
}

export type Screen = "play" | "dashboard" | "home" | "mods" | "clips" | "cosmetics" | "accounts" | "settings";
export type SettingsTab = "java" | "perf" | "look" | "hud" | "privacy" | "about";

export interface Toast {
  id: number;
  kind: "info" | "success" | "error";
  text: string;
}

export interface DownloadInfo {
  taskId: string;
  file: string;
  pct: number;
  bytesPerSec: number;
  at: number;
}

export interface LogEntry {
  id: number;
  level: LogLevel;
  line: string;
  ts: string;
}

interface Store {
  ready: boolean;
  screen: Screen;
  /** `tab` deep-links into a settings section; ignored for every other screen */
  setScreen: (s: Screen, tab?: SettingsTab) => void;
  settingsTab: SettingsTab | null;
  /** sessionId whose launch overlay the user dismissed; null re-shows it */
  overlayHiddenFor: string | null;
  setOverlayHidden: (sessionId: string | null) => void;

  accounts: Account[];
  activeAccount: Account | null;
  selectAccount: (uuid: string) => Promise<void>;
  removeAccount: (uuid: string) => Promise<void>;
  refreshAccount: (uuid: string) => Promise<void>;
  importOfficial: () => Promise<void>;
  syncAccounts: () => Promise<void>;

  versions: VersionSummary[];
  instances: Instance[];
  selectedInstanceId: string | null;
  selectInstance: (id: string) => void;
  selectedInstance: Instance | null;
  createInstance: (spec: InstanceSpec) => Promise<void>;
  deleteInstance: (id: string) => Promise<void>;
  installInstance: (id: string) => Promise<void>;

  modCatalog: ModCatalog | null;
  cosmetics: Cosmetic[];

  settings: Settings | null;
  patchSettings: (patch: Partial<Settings>) => Promise<void>;

  /** detected once at boot, shared by the settings picker and the summary strip */
  javaRuntimes: JavaRuntime[];
  /** physical RAM in MB, 0 when unknown — the memory slider's ceiling */
  systemMemoryMb: number;
  scanningJava: boolean;
  rescanJava: () => Promise<void>;

  news: NewsItem[];
  wallet: WalletInfo | null;
  walletTxs: WalletTx[];
  servers: ServerEntry[];
  /** live status by address; absent while the first probe is still out */
  serverStatus: Record<string, ServerStatus>;
  pingingServers: boolean;
  refreshServers: () => Promise<void>;
  addServer: (name: string, address: string) => Promise<void>;
  removeServer: (id: string) => Promise<void>;

  game: GameState;
  logs: LogEntry[];
  launch: (instanceId: string, server?: string) => Promise<void>;
  killGame: () => Promise<void>;
  clearLogs: () => void;

  loadout: Loadout | null;
  equip: (slot: keyof Loadout, itemId: string | null) => Promise<void>;

  downloads: DownloadInfo[];
  toasts: Toast[];
  toast: (kind: Toast["kind"], text: string) => void;
  dismissToast: (id: number) => void;
}

const Ctx = createContext<Store | null>(null);
let toastSeq = 0;
let logSeq = 0;

/* boot fallbacks — only reached when a core call fails outright */
const BOOT_SETTINGS: Settings = {
  javaPath: null,
  javaArgs: "-XX:+UseG1GC -XX:+ParallelRefProcEnabled -XX:MaxGCPauseMillis=200",
  memoryMb: 4096,
  concurrency: 8,
  theme: "dark",
  accent: "#F5D06E",
  language: "ko",
  telemetry: false,
};

const IDLE_GAME: GameState = {
  state: "idle", sessionId: null, instanceId: null, server: null, startedAt: null, exitCode: null,
};

/* a core answering over IPC fails per command — an offline manifest must not
   sink the whole boot and leave the splash up forever */
function soft<T>(p: Promise<T>, fallback: T, failed: string[]): Promise<T> {
  return p.catch((e) => {
    failed.push(errText(e));
    return fallback;
  });
}

const now = () =>
  new Date().toLocaleTimeString("en-GB", { hour12: false }) +
  "." +
  String(new Date().getMilliseconds()).padStart(3, "0");

export function StoreProvider({ children }: { children: ReactNode }) {
  const { t } = useT();
  const [ready, setReady] = useState(false);
  const [screen, setScreenState] = useState<Screen>("play");
  const [settingsTab, setSettingsTab] = useState<SettingsTab | null>(null);
  /** sessionId whose launch overlay the user dismissed — null shows it again */
  const [overlayHiddenFor, setOverlayHiddenFor] = useState<string | null>(null);

  /* screen switches animate through .screen-enter/.stagger CSS entrances —
     a View Transition here would snapshot the whole window on every nav, a
     full-window paint on the exact path the user says feels laggy */
  const setScreen = useCallback((s: Screen, tab?: SettingsTab) => {
    setSettingsTab(tab ?? null);
    setScreenState(s);
  }, []);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [activeUuid, setActiveUuid] = useState<string | null>(null);
  const [versions, setVersions] = useState<VersionSummary[]>([]);
  const [instances, setInstances] = useState<Instance[]>([]);
  const [selectedInstanceId, setSelectedInstanceId] = useState<string | null>(
    () => localStorage.getItem("pinion.v1.sel"),
  );
  const [modCatalog, setModCatalog] = useState<ModCatalog | null>(null);
  const [cosmetics, setCosmetics] = useState<Cosmetic[]>([]);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [news, setNews] = useState<NewsItem[]>([]);
  const [wallet, setWallet] = useState<WalletInfo | null>(null);
  const [walletTxs, setWalletTxs] = useState<WalletTx[]>([]);
  const [servers, setServers] = useState<ServerEntry[]>([]);
  const [serverStatus, setServerStatus] = useState<Record<string, ServerStatus>>({});
  const [pingingServers, setPingingServers] = useState(false);
  const [game, setGame] = useState<GameState>({
    state: "idle", sessionId: null, instanceId: null, server: null, startedAt: null, exitCode: null,
  });
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [loadout, setLoadout] = useState<Loadout | null>(null);
  const [javaRuntimes, setJavaRuntimes] = useState<JavaRuntime[]>([]);
  const [systemMemoryMb, setSystemMemoryMb] = useState(0);
  const [scanningJava, setScanningJava] = useState(false);
  const [downloads, setDownloads] = useState<DownloadInfo[]>([]);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const settingsRef = useRef<Settings | null>(null);
  const screenRef = useRef(screen);
  screenRef.current = screen;

  const dismissToast = useCallback((id: number) => {
    setToasts((ts) => ts.filter((x) => x.id !== id));
  }, []);

  const toast = useCallback(
    (kind: Toast["kind"], text: string) => {
      const id = ++toastSeq;
      setToasts((ts) => [...ts.slice(-3), { id, kind, text }]);
      window.setTimeout(() => dismissToast(id), 4200);
    },
    [dismissToast],
  );

  /* ── hydrate + subscribe ── */

  useEffect(() => {
    let alive = true;
    (async () => {
      const failed: string[] = [];
      const [accs, vers, insts, mods, cos, st, nw, sv, gs, wal, wtx] = await Promise.all([
        soft(core.auth_list(), [], failed),
        soft(core.versions_manifest(), [], failed),
        soft(core.instances_list(), [], failed),
        soft(core.mods_available(), { mods: [] }, failed),
        soft(core.cosmetics_catalog(), [], failed),
        soft(core.settings_get(), BOOT_SETTINGS, failed),
        soft(core.news_feed(), [], failed),
        soft(core.servers_list(), [], failed),
        soft(core.game_status(), IDLE_GAME, failed),
        /* economy panels degrade quietly — a core without the bridge yet is
           normal, not an error worth a boot toast */
        core.economy_wallet().catch(() => null),
        core.economy_transactions().catch(() => [] as WalletTx[]),
      ]);
      if (!alive) return;
      setAccounts(accs);
      setActiveUuid(getActiveAccountUuid());
      setVersions(vers);
      setInstances(insts);
      setModCatalog(mods);
      setCosmetics(cos);
      setSettings(st);
      settingsRef.current = st;
      setNews(nw);
      setWallet(wal);
      setWalletTxs(wtx);
      setServers(sv);
      setGame(gs);
      /* a run already in flight has been talking without us — take its tail so
         the console shows the session rather than starting from the next line */
      if (gs.sessionId) {
        core.game_log().then(
          (lines) =>
            alive &&
            setLogs(
              lines.map(({ level, line }) => ({
                id: ++logSeq,
                level,
                line,
                // stamping the whole backlog with the moment we asked for it
                // would date every line to the same millisecond
                ts: line.match(/^\[(\d{2}:\d{2}:\d{2})\]/)?.[1] ?? "",
              })),
            ),
          () => {},
        );
      }
      setSelectedInstanceId((sel) =>
        sel && insts.some((i) => i.id === sel) ? sel : insts[0]?.id ?? null,
      );
      setReady(true);
      if (failed.length > 0) toast("error", failed[0]);
      /* probing every JDK on the box takes a second — never hold up the boot */
      core.java_detect().then(
        (rs) => alive && setJavaRuntimes(rs),
        () => {},
      );
      core.system_memory_mb().then(
        (mb) => alive && setSystemMemoryMb(mb),
        () => {},
      );
      /* same for the servers: a dead host costs a five second timeout */
      if (sv.length > 0) {
        core.servers_ping(sv.map((s) => s.address)).then(
          (st) => alive && setServerStatus(st),
          () => {},
        );
      }
    })();

    const offInstall = core.on("install://stage", ({ instanceId, stage, pct }) => {
      setInstances((list) =>
        list.map((i) =>
          i.id === instanceId
            ? stage === "done"
              ? { ...i, installed: true, installing: null }
              : { ...i, installing: { stage, pct } }
            : i,
        ),
      );
      if (stage === "done") {
        setDownloads((d) => d.filter((x) => x.taskId !== `task-${instanceId}`));
        toast("success", t("instances.installDone"));
      }
    });

    const offDl = core.on("download://progress", ({ taskId, file, done, bytesPerSec }) => {
      setDownloads((d) => {
        const rest = d.filter((x) => x.taskId !== taskId);
        return [...rest, { taskId, file, pct: done * 100, bytesPerSec, at: Date.now() }];
      });
    });

    const offLog = core.on("game://log", ({ level, line }) => {
      setLogs((l) => [...l.slice(-900), { id: ++logSeq, level, line, ts: now() }]);
    });

    const offState = core.on("game://state", ({ sessionId, state, exitCode }) => {
      setGame((g) => (g.sessionId === sessionId ? { ...g, state, exitCode: exitCode ?? null } : g));
      if (state === "crashed") toast("error", t("console.crashedToast", { code: exitCode ?? -1 }));
      if (state === "closed") toast("info", t("console.closedToast"));
    });

    /* a hotkey save can land while the player is on any screen. The clips
       screen toasts its own save, so suppress the duplicate only there. */
    const offClipSaved = core.on("clips://saved", () => {
      if (screenRef.current !== "clips") toast("success", t("clips.savedToast"));
    });

    const offClipError = core.on("clips://error", () => {
      toast("error", t("clips.failed"));
    });

    /* PUBG's screen detector reports what it saw; the toast and chime are the
       only UI it gets, so it never interrupts play. */
    const offPubgEvent = core.on("clips://pubg-event", ({ kind }) => {
      const key = `clips.detected.${kind}`;
      const text = t(key);
      toast(
        "info",
        text.startsWith("clips.detected.") ? t("clips.detected.generic") : text,
      );
      momentChime(kind);
    });

    return () => {
      alive = false;
      offInstall();
      offDl();
      offLog();
      offState();
      offClipSaved();
      offClipError();
      offPubgEvent();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  /* loadout follows the active account */
  useEffect(() => {
    if (!activeUuid) {
      setLoadout(null);
      return;
    }
    core.cosmetics_equipped(activeUuid).then(setLoadout);
  }, [activeUuid]);

  /* persist selection */
  useEffect(() => {
    if (selectedInstanceId) localStorage.setItem("pinion.v1.sel", selectedInstanceId);
  }, [selectedInstanceId]);

  /* apply theme + accent to the document. The accent *fill* stays the
     brand hex on both themes; accent *text/line* lightens on dark so it
     clears contrast on ink surfaces (DESIGN.md §2). Legacy persisted
     "amoled" collapses to dark. */
  useEffect(() => {
    if (!settings) return;
    const root = document.documentElement;
    const theme = settings.theme === "light" ? "light" : "dark";
    root.dataset.theme = theme;
    const hex = settings.accent;
    const dark = theme === "dark";
    root.style.setProperty("--accent", dark ? relight(hex, 0.6, 0.7) : relight(hex, 0.26));
    root.style.setProperty("--accent-hover", dark ? relight(hex, 0.71, 0.66) : relight(hex, 0.18));
    root.style.setProperty("--accent-fill", hex);
    root.style.setProperty("--accent-fill-hover", relight(hex, dark ? 0.46 : 0.78));
    root.style.setProperty("--accent-soft", alpha(hex, dark ? 0.16 : 0.1));
    root.style.setProperty("--accent-line", alpha(hex, dark ? 0.42 : 0.3));
    root.style.setProperty("--accent-wash", alpha(hex, dark ? 0.13 : 0.07));
  }, [settings]);

  /* ── actions ── */

  const selectAccount = useCallback(async (uuid: string) => {
    await core.auth_select(uuid);
    setActiveUuid(uuid);
  }, []);

  const removeAccount = useCallback(
    async (uuid: string) => {
      await core.auth_remove(uuid);
      const list = await core.auth_list();
      setAccounts(list);
      setActiveUuid(getActiveAccountUuid());
      toast("info", t("accounts.removed"));
    },
    [toast, t],
  );

  const refreshAccount = useCallback(
    async (uuid: string) => {
      try {
        await core.auth_refresh(uuid);
        setAccounts(await core.auth_list());
        toast("success", t("accounts.refreshed"));
      } catch (e) {
        toast("error", errText(e));
      }
    },
    [toast, t],
  );

  const importOfficial = useCallback(async () => {
    try {
      const added = await core.auth_import_official();
      if (added.length === 0) toast("info", t("accounts.importNone"));
      else {
        toast("success", t("accounts.importSome", { n: added.length }));
        setAccounts(await core.auth_list());
        setActiveUuid(getActiveAccountUuid());
      }
    } catch (e) {
      toast("error", errText(e));
    }
  }, [toast, t]);

  const syncAccounts = useCallback(async () => {
    setAccounts(await core.auth_list());
    setActiveUuid(getActiveAccountUuid());
  }, []);

  const selectInstance = useCallback((id: string) => setSelectedInstanceId(id), []);

  /* Install runs to completion inside the command, so it is never awaited by a
     caller that owns UI state — the dialog closes, the card shows the bar. */
  const runInstall = useCallback(
    async (id: string) => {
      try {
        await core.instance_install(id);
        setInstances(await core.instances_list());
      } catch (e) {
        toast("error", errText(e));
        setInstances(await core.instances_list().catch(() => []));
      }
    },
    [toast],
  );

  const createInstance = useCallback(
    async (spec: InstanceSpec) => {
      const inst = await core.instance_create(spec);
      setInstances((l) => [...l, inst]);
      setSelectedInstanceId(inst.id);
      toast("success", t("instances.created"));
      void runInstall(inst.id);
    },
    [toast, t, runInstall],
  );

  const deleteInstance = useCallback(
    async (id: string) => {
      await core.instance_delete(id);
      setInstances((l) => l.filter((i) => i.id !== id));
      setSelectedInstanceId((sel) => (sel === id ? null : sel));
      toast("info", t("instances.deleted"));
    },
    [toast, t],
  );

  const installInstance = useCallback(
    async (id: string) => {
      toast("info", t("instances.installStarted"));
      void runInstall(id);
    },
    [toast, t, runInstall],
  );

  const rescanJava = useCallback(async () => {
    setScanningJava(true);
    try {
      setJavaRuntimes(await core.java_detect());
    } catch (e) {
      toast("error", errText(e));
    } finally {
      setScanningJava(false);
    }
  }, [toast]);

  const patchSettings = useCallback(async (patch: Partial<Settings>) => {
    const next = await core.settings_set(patch);
    settingsRef.current = next;
    setSettings(next);
  }, []);

  /* The card shows what the server said, so the list is only as true as its
     last probe. Kept out of the boot bundle: a dead host must not hold up the
     window coming up. */
  const serversRef = useRef<ServerEntry[]>([]);
  serversRef.current = servers;

  const refreshServers = useCallback(async () => {
    const list = serversRef.current;
    if (list.length === 0) {
      setServerStatus({});
      return;
    }
    setPingingServers(true);
    try {
      setServerStatus(await core.servers_ping(list.map((s) => s.address)));
    } catch {
      /* leave the last known status up rather than blanking the cards */
    } finally {
      setPingingServers(false);
    }
  }, []);

  const addServer = useCallback(
    async (name: string, address: string) => {
      const entry: ServerEntry = {
        id: `srv-${Date.now().toString(36)}`,
        name: name.trim() || address.trim(),
        address: address.trim(),
        motd: "",
        players: 0,
        maxPlayers: 0,
        pingMs: 0,
        hue: (Math.abs(hashCode(address)) % 36) * 10,
      };
      const next = [...serversRef.current, entry];
      setServers(next);
      await core.servers_save(next);
      void refreshServers();
    },
    [refreshServers],
  );

  const removeServer = useCallback(async (id: string) => {
    setServers((s) => {
      const next = s.filter((x) => x.id !== id);
      void core.servers_save(next);
      return next;
    });
  }, []);

  const launch = useCallback(
    async (instanceId: string, server?: string) => {
      try {
        const sessionId = server
          ? await core.launch_quickplay(instanceId, server)
          : await core.launch(instanceId);
        if (server) toast("info", t("toast.quickPlay", { server }));
        setGame((g) => ({
          ...g,
          state: "starting",
          sessionId,
          instanceId,
          server: server ?? null,
          startedAt: Date.now(),
        }));
      } catch (e) {
        toast("error", t("toast.launchFail", { reason: errText(e) }));
      }
    },
    [toast, t],
  );

  const killGame = useCallback(async () => {
    if (game.sessionId) {
      await core.game_kill(game.sessionId);
      toast("info", t("console.killed"));
    }
  }, [game.sessionId, toast, t]);

  const clearLogs = useCallback(() => setLogs([]), []);

  const equip = useCallback(
    async (slot: keyof Loadout, itemId: string | null) => {
      if (!activeUuid) return;
      await core.cosmetics_equip(activeUuid, slot, itemId);
      setLoadout(await core.cosmetics_equipped(activeUuid));
      const item = cosmetics.find((c) => c.id === itemId);
      if (item) toast("success", t("cosmetics.equippedToast", { name: item.name }));
    },
    [activeUuid, cosmetics, toast, t],
  );

  const activeAccount = useMemo(
    () => accounts.find((a) => a.uuid === activeUuid) ?? null,
    [accounts, activeUuid],
  );
  const selectedInstance = useMemo(
    () => instances.find((i) => i.id === selectedInstanceId) ?? null,
    [instances, selectedInstanceId],
  );

  const value: Store = {
    ready, screen, setScreen, settingsTab,
    overlayHiddenFor, setOverlayHidden: setOverlayHiddenFor,
    accounts, activeAccount, selectAccount, removeAccount, refreshAccount, importOfficial, syncAccounts,
    versions, instances, selectedInstanceId, selectInstance, selectedInstance,
    createInstance, deleteInstance, installInstance,
    modCatalog, cosmetics,
    settings, patchSettings,
    javaRuntimes, systemMemoryMb, scanningJava, rescanJava,
    news, wallet, walletTxs, servers, serverStatus, pingingServers, refreshServers, addServer, removeServer,
    game, logs, launch, killGame, clearLogs,
    loadout, equip,
    downloads, toasts, toast, dismissToast,
  };

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useStore(): Store {
  const s = useContext(Ctx);
  if (!s) throw new Error("useStore outside provider");
  return s;
}

/* color helpers for runtime accent injection */
/* a server keeps the same swatch across restarts because the colour comes from
   its address, not from the order it was added */
function hashCode(s: string): number {
  let h = 0;
  for (let i = 0; i < s.length; i++) h = (Math.imul(31, h) + s.charCodeAt(i)) | 0;
  return h;
}

function hexToRgb(hex: string): [number, number, number] {
  const h = hex.replace("#", "");
  const v = h.length === 3 ? h.split("").map((c) => c + c).join("") : h;
  return [parseInt(v.slice(0, 2), 16), parseInt(v.slice(2, 4), 16), parseInt(v.slice(4, 6), 16)];
}
function alpha(hex: string, a: number): string {
  const [r, g, b] = hexToRgb(hex);
  return `rgba(${r}, ${g}, ${b}, ${a})`;
}
/** Re-light an accent in HSL, keeping its hue. Mixing toward white instead
    desaturates — a warm accent turns salmon and a cool one turns chalk.
    `satScale` damps saturation for the light-on-dark case, where a straight
    lightness raise reads neon. */
function relight(hex: string, lightness: number, satScale = 1): string {
  const [r, g, b] = hexToRgb(hex).map((c) => c / 255);
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  const d = max - min;
  const s = d === 0 ? 0 : d / (1 - Math.abs(2 * l - 1));
  let h = 0;
  if (d !== 0) {
    if (max === r) h = ((g - b) / d) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    h *= 60;
    if (h < 0) h += 360;
  }
  const s2 = Math.min(1, s * satScale);
  const c = (1 - Math.abs(2 * lightness - 1)) * s2;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = lightness - c / 2;
  const seg = Math.floor(h / 60) % 6;
  const [r2, g2, b2] = [
    [c, x, 0], [x, c, 0], [0, c, x], [0, x, c], [x, 0, c], [c, 0, x],
  ][seg];
  return `#${[r2, g2, b2]
    .map((v) => Math.round((v + m) * 255).toString(16).padStart(2, "0"))
    .join("")}`;
}
