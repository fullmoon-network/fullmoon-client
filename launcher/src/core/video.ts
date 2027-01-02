import { Channel, convertFileSrc, invoke } from "@tauri-apps/api/core";
import { core } from "./client";
import type { Clip } from "./bindings";
import { clipCommandError, clipPublishError } from "./clipView";
import { createQueue } from "./uploads";

export interface Edit {
  id: string;
  start: number;
  end: number;
  cap: number;
  codec: "h264" | "hevc" | "av1";
}

// Desktop-only operations: do not simulate a successful encode or publish in MockCore.
export async function preview(id: string) {
  try {
    return convertFileSrc(await invoke<string>("clips_preview", { id }));
  } catch (e) {
    throw clipCommandError(e);
  }
}
export async function previewProxy(id: string) {
  const raw = await invoke<ArrayBuffer>("clips_preview_proxy", { id });
  const bytes = raw instanceof Uint8Array ? raw : new Uint8Array(raw);
  if (!bytes.byteLength) throw new Error("empty preview proxy");
  return URL.createObjectURL(new Blob([bytes], { type: "video/webm" }));
}
export const exportCopy = (edit: Edit) =>
  invoke<Clip>("clips_export", { edit }).catch((e) => {
    throw clipCommandError(e);
  });

export const connection = (token?: string) =>
  invoke<boolean>("clips_connection", { token: token ?? null }).catch((e) => {
    throw String(e) === "token" ? "token" : "vault";
  });
export const uploads = createQueue(
  {
    async publish(job, publication, report) {
      await uploadProtectionReady();
      const progress = new Channel<number>();
      progress.onmessage = report;
      return invoke<string>("clips_publish", { job, publication, progress }).catch(
        (e) => {
          throw clipPublishError(e);
        },
      );
    },
    cancel: (job) => invoke<void>("clips_cancel", { job }),
  },
  window.localStorage,
);

// Persist unfinished queue references in native storage as well. Cleanup runs
// without a mounted gallery (and after restarts), so UI-only locks are unsafe.
let protectionSync = Promise.resolve();
let lastProtectionKey: string | null = null;
function syncUploadProtection() {
  const ids = uploads.snapshot().filter((job) => job.state !== "done").map((job) => job.publication.edit.id);
  const key = [...new Set(ids)].sort().join("\n");
  if (key === lastProtectionKey) return;
  lastProtectionKey = key;
  protectionSync = protectionSync.catch(() => {}).then(() => core.clips_upload_holds(ids)).catch((error) => { lastProtectionKey = null; throw error; });
  // A failed sync retains the last native holds; no silent unprotection.
  void protectionSync.catch(() => {});
}
uploads.subscribe(syncUploadProtection);
syncUploadProtection();
export const uploadProtectionReady = () => {
  syncUploadProtection(); // retry a failed native synchronization before destructive actions
  return protectionSync;
};
