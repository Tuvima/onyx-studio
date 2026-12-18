// App-update behaviour shared by the sidebar notice and Settings (P18). Talks only to the Onyx API.
import { create } from "zustand";
import { useQuery } from "@tanstack/react-query";
import { checkForUpdate, getUpdateSettings } from "./api";
import type { DownloadItem } from "./api";

const DAY_MS = 24 * 60 * 60 * 1000;

/** What is happening to the update on this device. */
export type UpdatePhase = "idle" | "downloading" | "ready" | "failed";

interface UpdateStore {
  phase: UpdatePhase;
  /** The person chose to restart, but a reply or download was running: restart as soon as both finish. */
  restartWhenIdle: boolean;
  /** Showing "Restart when the download finishes?" */
  asking: boolean;
  setPhase: (phase: UpdatePhase) => void;
  setRestartWhenIdle: (v: boolean) => void;
  setAsking: (v: boolean) => void;
  reset: () => void;
}

export const useUpdateStore = create<UpdateStore>((set) => ({
  phase: "idle",
  restartWhenIdle: false,
  asking: false,
  setPhase: (phase) => set({ phase }),
  setRestartWhenIdle: (restartWhenIdle) => set({ restartWhenIdle }),
  setAsking: (asking) => set({ asking }),
  reset: () => set({ phase: "idle", restartWhenIdle: false, asking: false }),
}));

/** Why a restart has to wait, or null when it is safe now. A reply or a model download is never cut off. */
export function restartBlock(busy: { replyStreaming: boolean; modelDownloading: boolean }): "reply" | "download" | null {
  if (busy.modelDownloading) return "download";
  if (busy.replyStreaming) return "reply";
  return null;
}

/** True while any model download is still moving. */
export function anyDownloadRunning(items: DownloadItem[]): boolean {
  return items.some((d) => d.state === "queued" || d.state === "downloading" || d.state === "verifying");
}

/** The question shown when a restart has to wait. */
export function restartQuestion(block: "reply" | "download"): string {
  return block === "download" ? "Restart when the download finishes?" : "Restart when the reply finishes?";
}

/**
 * Checks for a new app version on start and then daily, unless the person turned that off.
 * `refetch()` checks right now (Settings › Check now).
 */
export function useUpdateCheck() {
  const settings = useQuery({ queryKey: ["update-settings"], queryFn: getUpdateSettings });
  const auto = settings.data?.autoCheck ?? false;
  return useQuery({
    queryKey: ["app-update"],
    queryFn: checkForUpdate,
    enabled: auto,
    staleTime: DAY_MS,
    refetchInterval: DAY_MS,
    refetchOnWindowFocus: false,
    retry: false,
  });
}
