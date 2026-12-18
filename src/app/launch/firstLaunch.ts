// First launch without a wizard: the PC check runs silently, then a host lands on Models and a client on Connect.
import { useQuery } from "@tanstack/react-query";
import { getHardwareReport, getSetupStateRaw, saveSetupStateRaw, setRole } from "../../lib/api";

export const LAUNCH_KEY = ["launch-state"] as const;

/** Where a first launch goes (null: nowhere, open normally). */
export type Landing = "/models" | "/connect" | null;

interface Saved {
  done?: boolean;
  [key: string]: unknown;
}

async function readSaved(): Promise<Saved> {
  try {
    const raw = await getSetupStateRaw();
    return raw && typeof raw === "object" ? (raw as Saved) : {};
  } catch {
    return {};
  }
}

/** Marks the first launch as handled (a host does this at once; a client when it has connected). Keeps anything else saved. */
export async function markLaunchDone(): Promise<void> {
  await saveSetupStateRaw({ ...(await readSaved()), done: true });
}

/**
 * Decides where this launch opens. An install that finished the old setup (`done`) opens normally.
 * A new one is checked silently: hosts (and limited hosts) go to Models, clients to Connect until they have connected.
 */
export async function decideLanding(): Promise<Landing> {
  if ((await readSaved()).done === true) return null;
  try {
    const report = await getHardwareReport();
    await setRole(report.role);
    if (report.role === "client") return "/connect";
    await markLaunchDone();
    return "/models";
  } catch {
    return null; // never block the app on the check; Settings › Computer shows the role
  }
}

export function useFirstLaunch() {
  return useQuery({ queryKey: LAUNCH_KEY, queryFn: decideLanding, staleTime: Infinity });
}
