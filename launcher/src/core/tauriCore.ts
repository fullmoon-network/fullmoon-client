import { Channel, convertFileSrc } from "@tauri-apps/api/core";

/* tauriCore.ts — the contract, spoken over IPC.

   Every method is a thin `invoke` of the identically-named Rust command;
   the arguments are camelCase because that is what the Rust side declares.
   Commands the core has not implemented yet reject with the core's own
   message ("not implemented yet: …") — the UI surfaces that rather than
   pretending the call worked. */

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
  DeviceCodePrompt,
  GameState,
  HudConfig,
  InstalledMod,
  Instance,
  InstancePatch,
  InstanceSpec,
  JavaRuntime,
  Loadout,
  ModCatalog,
  NewsItem,
  ShaderStatus,
  WalletInfo,
  WalletTx,
  PinionCore,
  ReplayBridgeApplyResult,
  ReplayBridgeSnapshot,
  ReplayEditResult,
  ReplayHighlightRequest,
  ReplayInspection,
  ReplayMediaItem,
  ReplayPresetRequest,
  ReplayStudioHandoff,
  ReplayStudioRequest,
  ServerEntry,
  ServerStatus,
  Settings,
  VersionSummary,
  CoreEventName,
  CoreEvents,
  LaunchOpts,
  LogLevel,
} from "./bindings";
import { clipCommandError, clipEventPayload, clipSettingsView } from "./clipView";
import type {
  StudioAsset,
  StudioMediaImportResult,
  StudioPeaks,
  StudioProject,
  StudioProjectSummary,
  StudioProxy,
  StudioPreviewTrimRequest,
  StudioPreviewTrimResult,
  StudioRenderRequest,
  StudioRenderResult,
} from "../studio/types";

type Invoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

interface TauriInternals {
  invoke: Invoke;
}

export function hasTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export class TauriCore implements PinionCore {
  private readonly api: TauriInternals;

  constructor() {
    this.api = (window as unknown as { __TAURI_INTERNALS__: TauriInternals }).__TAURI_INTERNALS__;
  }

  private call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
    return this.api.invoke<T>(cmd, args ?? {});
  }

  /* Clip rejections cross IPC as raw core text (OBS endpoints, ports, file
     paths). Normalize them to the stable codes the clip UI maps. */
  private clipCall<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
    return this.call<T>(cmd, args).catch((e) => {
      throw clipCommandError(e);
    });
  }

  // auth
  auth_begin_device_code = () => this.call<DeviceCodePrompt>("auth_begin_device_code");
  auth_poll = (session: string) => this.call<AuthStatus>("auth_poll", { session });
  auth_login_authcode = () => this.call<Account>("auth_login_authcode");
  auth_import_official = () => this.call<Account[]>("auth_import_official");

  /* the active account lives in Rust state; cache it here so the store can
     read it synchronously right after the list it always awaits first */
  private activeUuid: string | null = null;

  auth_list = async () => {
    const [list, active] = await Promise.all([
      this.call<Account[]>("auth_list"),
      this.call<string | null>("auth_active"),
    ]);
    this.activeUuid = active;
    return list;
  };
  getActiveUuid = () => this.activeUuid;
  auth_select = async (uuid: string) => {
    await this.call<void>("auth_select", { uuid });
    this.activeUuid = uuid;
  };
  auth_remove = (uuid: string) => this.call<void>("auth_remove", { uuid });
  auth_refresh = (uuid: string) => this.call<Account>("auth_refresh", { uuid });
  auth_add_offline = (username: string) => this.call<Account>("auth_add_offline", { username });

  // versions / instances
  versions_cached = () => this.call<VersionSummary[]>("versions_cached");
  versions_manifest = () => this.call<VersionSummary[]>("versions_manifest");
  instances_list = () => this.call<Instance[]>("instances_list");
  instance_create = (spec: InstanceSpec) => this.call<Instance>("instance_create", { spec });
  instance_update = (id: string, patch: InstancePatch) =>
    this.call<Instance>("instance_update", { id, patch });
  instance_delete = (id: string) => this.call<void>("instance_delete", { id });
  instance_install = (id: string) => this.call<string>("instance_install", { id });

  // mods
  mods_available = () => this.call<ModCatalog>("mods_available");
  mods_list = (instanceId: string) => this.call<InstalledMod[]>("mods_list", { instanceId });
  mod_toggle = (instanceId: string, modId: string, enabled: boolean) =>
    this.call<void>("mod_toggle", { instanceId, modId, enabled });
  mod_favorite = (instanceId: string, modId: string, favorite: boolean) =>
    this.call<void>("mod_favorite", { instanceId, modId, favorite });
  shaders_status = (instanceId: string) =>
    this.call<ShaderStatus>("shaders_status", { instanceId });
  shaders_install = (instanceId: string) =>
    this.call<ShaderStatus>("shaders_install", { instanceId });
  shaders_set_enabled = (instanceId: string, enabled: boolean) =>
    this.call<ShaderStatus>("shaders_set_enabled", { instanceId, enabled });

  // launch
  launch = (instanceId: string, opts?: LaunchOpts) =>
    this.call<string>("launch", { instanceId, opts: opts ?? null });
  launch_quickplay = (instanceId: string, server: string) =>
    this.call<string>("launch_quickplay", { instanceId, server });
  game_kill = (sessionId: string) => this.call<void>("game_kill", { sessionId });
  game_status = () => this.call<GameState>("game_status");
  game_log = () => this.call<{ sessionId: string; level: LogLevel; line: string }[]>("game_log");

  // cosmetics / hud
  cosmetics_catalog = () => this.call<Cosmetic[]>("cosmetics_catalog");
  cosmetics_equipped = (uuid: string) => this.call<Loadout>("cosmetics_equipped", { uuid });
  cosmetics_equip = (uuid: string, slot: CosmeticSlot, itemId: string | null) =>
    this.call<void>("cosmetics_equip", { uuid, slot, itemId });
  hud_get = (instanceId: string) => this.call<HudConfig>("hud_get", { instanceId });
  hud_set = (instanceId: string, cfg: HudConfig) => this.call<void>("hud_set", { instanceId, cfg });
  hud_reset = (instanceId: string) => this.call<HudConfig>("hud_reset", { instanceId });

  // settings
  settings_get = () => this.call<Settings>("settings_get");
  settings_set = (patch: Partial<Settings>) => this.call<Settings>("settings_set", { patch });
  java_detect = () => this.call<JavaRuntime[]>("java_detect");
  system_memory_mb = () => this.call<number>("system_memory_mb");

  // home
  news_feed = () => this.call<NewsItem[]>("news_feed");
  economy_wallet = () => this.call<WalletInfo>("economy_wallet");
  economy_transactions = () => this.call<WalletTx[]>("economy_transactions");
  servers_list = () => this.call<ServerEntry[]>("servers_list");
  servers_save = (list: ServerEntry[]) => this.call<void>("servers_save", { list });
  servers_ping = (addresses: string[]) =>
    this.call<Record<string, ServerStatus>>("servers_ping", { addresses });

  // clips
  clips_pin = (id: string, pinned: boolean) => this.clipCall<Clip>("clips_pin", { id, pinned });
  clips_storage_stats = () => this.clipCall<ClipStorageStats>("clips_storage_stats");
  clips_cleanup = () => this.clipCall<ClipCleanupResult>("clips_cleanup");
  clips_extract_event_clips = (id: string) => this.clipCall<Clip[]>("clips_extract_event_clips", { id });
  clips_upload_holds = (ids: string[]) => this.clipCall<void>("clips_upload_holds", { ids });
  clips_list = () => this.clipCall<Clip[]>("clips_list");
  clips_status = () => this.clipCall<ClipStatus>("clips_status");
  clips_save = () => this.clipCall<Clip>("clips_save");
  clips_replay_start = () => this.clipCall<ClipStatus>("clips_replay_start");
  clips_replay_stop = () => this.clipCall<ClipStatus>("clips_replay_stop");
  clips_delete = (id: string) => this.clipCall<void>("clips_delete", { id });
  clips_reveal = (id: string) => this.clipCall<void>("clips_reveal", { id });
  clips_open = (id: string) => this.clipCall<void>("clips_open", { id });
  clips_settings_get = async (): Promise<ClipSettings> =>
    clipSettingsView(await this.clipCall<CoreClipSettings>("clips_settings_get"));
  clips_settings_set = async (patch: Partial<ClipSettings>): Promise<ClipSettings> =>
    clipSettingsView(await this.clipCall<CoreClipSettings>("clips_settings_set", { patch }));
  clips_thumbnail = (id: string) => this.clipCall<string | null>("clips_thumbnail", { id });

  // replaymod
  replaymod_list = () => this.call<ReplayMediaItem[]>("replaymod_list");
  replaymod_inspect = (id: string) =>
    this.call<ReplayInspection>("replaymod_inspect", { id });
  replaymod_thumbnail = (id: string) =>
    this.call<string | null>("replaymod_thumbnail", { id });
  replaymod_apply_preset = (req: ReplayPresetRequest) =>
    this.call<ReplayEditResult>("replaymod_apply_preset", { req });
  replaymod_inject_highlights = (req: ReplayHighlightRequest) =>
    this.call<ReplayEditResult>("replaymod_inject_highlights", { req });
  replaymod_send_to_studio = (req: ReplayStudioRequest) =>
    this.call<ReplayStudioHandoff>("replaymod_send_to_studio", { req });
  replaymod_restore_camera = (id: string) =>
    this.call<ReplayEditResult>("replaymod_restore_camera", { id });
  replaymod_reveal = (id?: string | null) =>
    this.call<void>("replaymod_reveal", { id: id ?? null });
  replaymod_bridge_status = () =>
    this.call<ReplayBridgeSnapshot>("replaymod_bridge_status");
  replaymod_bridge_apply = (id: string) =>
    this.call<ReplayBridgeApplyResult>("replaymod_bridge_apply", { id });

  // studio
  studio_project_save = (project: StudioProject) =>
    this.call<StudioProjectSummary>("studio_project_save", { project });
  studio_project_list = () => this.call<StudioProjectSummary[]>("studio_project_list");
  studio_project_load = (id: string) => this.call<StudioProject>("studio_project_load", { id });
  studio_project_delete = (id: string) => this.call<void>("studio_project_delete", { id });
  studio_recovery_save = (project: StudioProject) =>
    this.call<void>("studio_recovery_save", { project });
  studio_recovery_load = () => this.call<StudioProject | null>("studio_recovery_load");
  studio_recovery_clear = () => this.call<void>("studio_recovery_clear");
  studio_media_import = (paths: string[]) =>
    this.call<StudioMediaImportResult>("studio_media_import", { paths });
  studio_media_preview = async (asset: StudioAsset) => {
    const path = await this.call<string>("studio_media_preview", { asset });
    return convertFileSrc(path);
  };
  studio_proxy = async (asset: StudioAsset, height: 480 | 720) => {
    const proxy = await this.call<StudioProxy>("studio_proxy", { asset, height });
    return { ...proxy, url: convertFileSrc(proxy.path) };
  };
  studio_peaks = (asset: StudioAsset) => this.call<StudioPeaks>("studio_peaks", { asset });
  studio_frame = (asset: StudioAsset, atSec: number, width: number) =>
    this.call<string | null>("studio_frame", { asset, atSec, width });
  studio_render = (
    req: StudioRenderRequest,
    progress: (pct: number) => void,
    destination?: string | null,
    renderId?: string,
  ) => {
    const channel = new Channel<number>();
    channel.onmessage = progress;
    const payload = destination === undefined ? req : { ...req, destination };
    return this.call<StudioRenderResult>("studio_render", {
      req: payload,
      progress: channel,
      ...(renderId === undefined ? {} : { renderId }),
    });
  };
  studio_render_cancel = (renderId: string) =>
    this.call<void>("studio_render_cancel", { renderId });
  studio_preview_trim = (req: StudioPreviewTrimRequest) =>
    this.call<StudioPreviewTrimResult>("studio_preview_trim", { req });

  /* Events go through the event plugin, not the raw internals object — the
     internals only carry `invoke`. Registration is async while the store's
     subscribe API is not, so unsubscribing before it lands must still take. */
  on<E extends CoreEventName>(event: E, cb: (payload: CoreEvents[E]) => void): () => void {
    let stop: (() => void) | null = null;
    let cancelled = false;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<CoreEvents[E]>(event, (e) =>
          cb(clipEventPayload(event, e.payload) as CoreEvents[E]),
        ),
      )
      .then((un) => {
        if (cancelled) un();
        else stop = un;
      });
    return () => {
      cancelled = true;
      stop?.();
    };
  }
}
