import { useQuery } from "@tanstack/react-query";
import { getCatalog, recommend } from "../../lib/api";
import type { Goal } from "../../lib/api";

/** The catalog (for names and abilities) and the models that suit this PC and these goals. */
export function useCatalogAndRecommendations(goals: Goal[]) {
  const key = [...goals].sort();
  const catalog = useQuery({ queryKey: ["catalog"], queryFn: getCatalog });
  const recs = useQuery({ queryKey: ["recommend", key], queryFn: () => recommend(goals) });
  return { catalog, recs };
}
