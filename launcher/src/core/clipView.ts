import type { ClipSettings } from "./bindings";

/** The webview only needs the user-facing clip toggles. The native core keeps
 *  its capture wiring (OBS endpoint/port, password, ffmpeg path) in-process;
 *  this rebuilds the UI-facing record from a whitelist so no extra field a
 *  core build happens to serialize can ride along into the webview. */
export function clipSettingsView(raw: unknown): ClipSettings {
  const source = (raw ?? {}) as Record<string, unknown>;
  return {
    maxStorageGb: typeof source.maxStorageGb === "number" && Number.isFinite(source.maxStorageGb) && source.maxStorageGb >= 0.1 && source.maxStorageGb <= 10000 ? source.maxStorageGb : 10,
    retentionDays: typeof source.retentionDays === "number" && Number.isInteger(source.retentionDays) && source.retentionDays >= 1 && source.retentionDays <= 36500 ? source.retentionDays : 30,
    autoTrimEvents: typeof source.autoTrimEvents === "boolean" ? source.autoTrimEvents : true,
    enabled: typeof source.enabled === "boolean" ? source.enabled : true,
    automatic: typeof source.automatic === "boolean" ? source.automatic : true,
    hotkey:
      typeof source.hotkey === "string" && source.hotkey.trim().length > 0
        ? source.hotkey
        : "F8",
  };
}

/** `clips://error` can carry the core's raw OBS/transport message (endpoint,
 *  port, auth failure). The webview only ever receives a stable code. */
export function clipEventPayload(event: string, payload: unknown): unknown {
  return event === "clips://error" ? { message: "failed" } : payload;
}

/** Clip command rejections cross IPC as text too. Keep the stable codes the
 *  UI maps ("hotkey", "busy") and collapse detailed core failures to "failed". */
export function clipCommandError(error: unknown): string {
  const raw = String(error);
  return raw === "hotkey" || raw === "busy" ? raw : "failed";
}

const PUBLISH_ERRORS = [
  "token",
  "vault",
  "limit",
  "metadata",
  "encode",
  "network",
  "unavailable",
  "interrupted",
  "busy",
  "cancelled",
] as const;

/** Publication failures use stable protocol codes (plus `rate[:wait]`). A raw
 *  transport/OS string from the core collapses to `network` here, before it
 *  can be persisted in the upload queue or handed to a component. */
export function clipPublishError(error: unknown): string {
  const raw = String(error);
  if (raw === "rate" || /^rate:\d+$/.test(raw)) return raw;
  return (PUBLISH_ERRORS as readonly string[]).includes(raw) ? raw : "network";
}
