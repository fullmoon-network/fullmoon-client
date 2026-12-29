import type { ClipSettings } from "./bindings";

/** The webview only needs the user-facing clip toggles. The native core keeps
 *  its capture wiring (OBS endpoint/port, password, ffmpeg path) in-process;
 *  this rebuilds the UI-facing record from a whitelist so no extra field a
 *  core build happens to serialize can ride along into the webview. */
export function clipSettingsView(raw: unknown): ClipSettings {
  const source = (raw ?? {}) as Record<string, unknown>;
  return {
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
