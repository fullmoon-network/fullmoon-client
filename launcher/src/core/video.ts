import { Channel, convertFileSrc, invoke } from "@tauri-apps/api/core";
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
    publish(job, publication, report) {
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
