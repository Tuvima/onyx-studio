import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { ModelRef } from "../../lib/api";

interface Prefs {
  /** The model used last, so a new chat starts with it. */
  lastModel: ModelRef | null;
  setLastModel: (m: ModelRef) => void;
}

export const usePrefs = create<Prefs>()(
  persist(
    (set) => ({
      lastModel: null,
      setLastModel: (lastModel) => set({ lastModel }),
    }),
    { name: "onyx.prefs" },
  ),
);
