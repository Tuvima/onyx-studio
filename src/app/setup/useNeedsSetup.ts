import { useQuery } from "@tanstack/react-query";
import { getSetupState } from "./setupApi";

export const SETUP_STATE_KEY = ["setup-state"] as const;

/**
 * Whether the first-launch wizard still has to run. `loading` is true until the saved state is read,
 * so the planner's redirect should wait for it.
 */
export function useNeedsSetup(): { needsSetup: boolean; loading: boolean } {
  const q = useQuery({ queryKey: SETUP_STATE_KEY, queryFn: getSetupState, staleTime: 0 });
  return { needsSetup: q.data ? !q.data.done : false, loading: q.isLoading };
}
