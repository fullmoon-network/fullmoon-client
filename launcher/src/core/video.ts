import { Channel, convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { Clip } from "./bindings";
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
  return convertFileSrc(await invoke<string>("clips_preview", { id }));
}
export const exportCopy = (edit: Edit) =>
  invoke<Clip>("clips_export", { edit });

export const connection = (token?: string) =>
  invoke<boolean>("clips_connection", { token: token ?? null });
export const uploads = createQueue(
  {
    publish(job, publication, report) {
      const progress = new Channel<number>();
      progress.onmessage = report;
      return invoke<string>("clips_publish", { job, publication, progress });
    },
    cancel: (job) => invoke<void>("clips_cancel", { job }),
  },
  window.localStorage,
);
