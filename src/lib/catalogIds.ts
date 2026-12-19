// Community and added models have the id `owner/repo`. Records saved before 0.8 hold only the repository name:
// such an old id names a model only when exactly one model has that name.
import type { CatalogModel } from "./api";

/** The part after the last `/`. */
export function shortId(id: string): string {
  return id.slice(id.lastIndexOf("/") + 1);
}

/** The model an id names (exact, or an old short id that only one model has). */
export function findModel<T extends { id: string }>(catalog: readonly T[], id: string): T | undefined {
  const exact = catalog.find((m) => m.id === id);
  if (exact || id.includes("/")) return exact;
  const hits = catalog.filter((m) => m.id.includes("/") && shortId(m.id) === id);
  return hits.length === 1 ? hits[0] : undefined;
}

/** True when a saved id (maybe an old short one) names the model `modelId`. */
export function idMatches(catalog: readonly CatalogModel[], stored: string | null | undefined, modelId: string): boolean {
  if (!stored) return false;
  return stored === modelId || findModel(catalog, stored)?.id === modelId;
}
