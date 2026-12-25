import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { Clip } from "./bindings";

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
export const exportCopy = (edit: Edit) => invoke<Clip>("clips_export", { edit });
