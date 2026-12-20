import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { ModelRef } from "../../lib/api";

interface Prefs {
  /** The model used last, so a new chat starts with it. */
  lastModel: ModelRef | null;
  setLastModel: (m: ModelRef) => void;
  /** Chats where the person turned "Tools" on (by chat id; "new" is a chat not started yet). Off by default. */
  toolsOn: Record<string, boolean>;
  setToolsOn: (chatId: string, on: boolean) => void;
  /** Settings > Advanced: read each new reply aloud with the system's voice. Off by default. */
  readAloud: boolean;
  setReadAloud: (on: boolean) => void;
  /** 0.9.1: pictures in every chat are blurred until shown one at a time (chat header and Settings > General). Off by default. */
  hidePictures: boolean;
  setHidePictures: (hide: boolean) => void;
}

export const usePrefs = create<Prefs>()(
  persist(
    (set) => ({
      lastModel: null,
      setLastModel: (lastModel) => set({ lastModel }),
      toolsOn: {},
      setToolsOn: (chatId, on) => set((s) => ({ toolsOn: { ...s.toolsOn, [chatId]: on } })),
      readAloud: false,
      setReadAloud: (readAloud) => set({ readAloud }),
      hidePictures: false,
      setHidePictures: (hidePictures) => set({ hidePictures }),
    }),
    { name: "onyx.prefs" },
  ),
);
