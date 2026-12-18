import { useState } from "react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Search } from "lucide-react";
import { searchHfModels } from "../../lib/api";
import type { HfSearchResult } from "../../lib/api";
import { Badge, Button, ErrorState, formatBytes, toShownError } from "../../components";

/** The words under a result that is not from Basalt or Onyx Studio. */
export const COMMUNITY_LABEL = "Community upload · not checked by Onyx Studio";

/**
 * Models › Discover › "Search Hugging Face": looks for repositories that hold Basalt model files. A result that is
 * not in the list yet is added to it as a community upload (the fit check and the version list work as for any
 * model); opening a result shows it in the model page.
 */
export function HfSearch({ query, onOpen }: { query: string; onOpen: (modelId: string) => void }) {
  const qc = useQueryClient();
  const [results, setResults] = useState<HfSearchResult[] | null>(null);
  const search = useMutation({
    mutationFn: () => searchHfModels(query.trim()),
    onSuccess: async (found) => {
      setResults(found);
      // Found repositories are now part of the catalog.
      await qc.invalidateQueries({ queryKey: ["catalog"] });
    },
  });

  return (
    <div className="flex flex-col gap-2 px-4 pb-2">
      <div>
        <Button size="sm" variant="ghost" disabled={search.isPending} onClick={() => search.mutate()} leading={<Search size={14} aria-hidden="true" />}>
          {search.isPending ? "Searching Hugging Face…" : query.trim() ? `Search Hugging Face for “${query.trim()}”` : "Search Hugging Face"}
        </Button>
      </div>
      {search.isError ? <ErrorState message={toShownError(search.error).message} details={toShownError(search.error).details} fixLabel="Try again" onFix={() => search.mutate()} /> : null}
      {results ? (
        <section aria-label="Hugging Face results" className="flex flex-col gap-1.5 rounded-lg bg-stone-900 p-3">
          {results.length === 0 ? (
            <p className="m-0 text-text-secondary">No Basalt models found for that search. Try other words.</p>
          ) : (
            <ul className="m-0 flex list-none flex-col gap-2 p-0">
              {results.map((r) => (
                <li key={r.repo} className="flex flex-col gap-1 border-t border-stone-850 pt-2 first:border-0 first:pt-0">
                  <span className="flex flex-wrap items-center gap-2">
                    <span className="font-semibold text-stone-50">{r.modelId}</span>
                    {r.community ? <Badge tone="warn">Community</Badge> : <Badge tone="neutral">In the list</Badge>}
                  </span>
                  <span className="text-xs text-text-secondary">
                    {r.community ? `${COMMUNITY_LABEL} · ` : ""}Uploaded by {r.uploader}
                  </span>
                  <span className="text-xs text-text-secondary">
                    {r.packs.length} {r.packs.length === 1 ? "version" : "versions"} · from {formatBytes(Math.min(...r.packs.map((p) => p.totalSize)))}
                    {r.downloads != null ? ` · ${r.downloads.toLocaleString("en-US")} downloads` : ""}
                  </span>
                  <div>
                    <Button size="sm" variant="ghost" aria-label={`Open ${r.modelId}`} onClick={() => onOpen(r.modelId)}>
                      Open
                    </Button>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </section>
      ) : null}
    </div>
  );
}
