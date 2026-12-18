import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { listCleanup, removeCleanup } from "../../lib/api";
import type { CleanupItem } from "../../lib/api";
import { Button, Card, Dialog, ErrorState, formatBytes, toShownError } from "../../components";

/** "Last used 12 Oct 2026". */
function lastUsedText(item: CleanupItem): string | null {
  return item.lastUsed ? `Last used ${new Date(item.lastUsed * 1000).toLocaleDateString("en-US", { year: "numeric", month: "short", day: "numeric" })}` : null;
}

/**
 * Settings › This computer › Free up space: models not used for 30 days, old Basalt versions beyond the one kept for
 * "Go back", unfinished downloads and saved pages. Each row has its own Remove, behind a confirm that says exactly
 * what will be deleted. Models you added yourself, the model in use and the Basalt you can go back to are never listed.
 */
export function FreeUpSpace() {
  const qc = useQueryClient();
  const items = useQuery({ queryKey: ["cleanup"], queryFn: listCleanup, staleTime: 0 });
  const [asking, setAsking] = useState<CleanupItem | null>(null);
  const [freed, setFreed] = useState<number | null>(null);
  const remove = useMutation({
    mutationFn: (item: CleanupItem) => removeCleanup(item.id, true),
    onSuccess: async (bytes) => {
      setFreed(bytes);
      setAsking(null);
      await Promise.all(["cleanup", "local-models", "install-status", "basalt-update", "drives"].map((k) => qc.invalidateQueries({ queryKey: [k] })));
    },
    onError: () => setAsking(null),
  });
  const rows = items.data ?? [];
  const total = rows.reduce((n, r) => n + r.size, 0);

  return (
    <Card title="Free up space" description="Things Onyx Studio downloaded that you aren't using. Nothing is removed until you confirm it, and models you added yourself are never listed.">
      {items.error ? <ErrorState message={toShownError(items.error).message} details={toShownError(items.error).details} fixLabel="Try again" onFix={() => void items.refetch()} /> : null}
      {remove.error ? <ErrorState message={toShownError(remove.error).message} details={toShownError(remove.error).details} fixLabel="OK" onFix={() => remove.reset()} /> : null}
      {freed !== null ? (
        <p role="status" className="m-0 text-ok">
          Freed {formatBytes(freed)}.
        </p>
      ) : null}
      {items.isLoading ? (
        <p className="m-0 text-text-secondary" aria-busy="true">
          Looking for things you can remove…
        </p>
      ) : rows.length === 0 && !items.error ? (
        <p className="m-0 text-text-secondary">Nothing to clean up right now.</p>
      ) : (
        <>
          <p className="m-0 text-text-secondary">You could free up to {formatBytes(total)}.</p>
          <ul aria-label="Things you can remove" className="m-0 flex list-none flex-col gap-0 p-0">
            {rows.map((r) => (
              <li key={r.id} className="flex flex-wrap items-center gap-3 border-t border-stone-850 py-3 first:border-0 first:pt-0">
                <div className="flex min-w-[220px] flex-1 flex-col gap-0.5">
                  <span className="font-semibold text-stone-50">{r.title}</span>
                  <span className="text-text-secondary">{r.detail}</span>
                  {lastUsedText(r) ? <span className="text-xs text-text-secondary">{lastUsedText(r)}</span> : null}
                </div>
                <span className="text-stone-200">{formatBytes(r.size)}</span>
                <Button variant="ghost" aria-label={`Remove ${r.title}`} disabled={remove.isPending} onClick={() => { setFreed(null); setAsking(r); }}>
                  Remove
                </Button>
              </li>
            ))}
          </ul>
        </>
      )}
      <Dialog
        open={asking !== null}
        onClose={() => setAsking(null)}
        title={`Remove ${asking?.title ?? ""}?`}
        description={asking?.confirm}
        footer={
          <>
            <Button variant="ghost" onClick={() => setAsking(null)}>
              Keep it
            </Button>
            <Button variant="danger" disabled={remove.isPending} onClick={() => asking && remove.mutate(asking)}>
              Remove
            </Button>
          </>
        }
      />
    </Card>
  );
}
