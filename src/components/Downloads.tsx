import { useEffect, useRef, useState } from "react";
import { Link, useNavigate } from "react-router";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Download, X } from "lucide-react";
import { getCatalog, listDownloads, listLocalModels, onDownload, startServer } from "../lib/api";
import type { DownloadItem } from "../lib/api";
import { Button } from "./Button";
import { cx } from "./cx";
import { shortId } from "../lib/catalogIds";

/** Downloads that are still going (anything not finished, paused, failed or cancelled). */
export function activeDownloads(items: DownloadItem[]): DownloadItem[] {
  return items.filter((d) => d.state === "downloading" || d.state === "verifying" || d.state === "queued");
}

/** Overall percent of the active downloads, 0 to 100. */
export function overallPercent(items: DownloadItem[]): number {
  const total = items.reduce((n, d) => n + d.totalSize, 0);
  const done = items.reduce((n, d) => n + Math.min(d.doneBytes, d.totalSize), 0);
  return total > 0 ? Math.min(100, Math.floor((done / total) * 100)) : 0;
}

/**
 * The downloads, kept current on every screen: the list is read once, pushed events update it, and it is read again
 * every few seconds while something is going (so numbers keep moving even if an event is missed).
 */
export function useDownloads(): DownloadItem[] {
  const qc = useQueryClient();
  const q = useQuery({
    queryKey: ["downloads"],
    queryFn: listDownloads,
    refetchInterval: (query) => (activeDownloads(query.state.data ?? []).length > 0 ? 1500 : false),
  });
  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    void onDownload((d: DownloadItem) => {
      qc.setQueryData<DownloadItem[]>(["downloads"], (old = []) => (old.some((x) => x.id === d.id) ? old.map((x) => (x.id === d.id ? d : x)) : [...old, d]));
      if (d.state === "done") void qc.invalidateQueries({ queryKey: ["local-models"] });
    }).then((u) => {
      if (cancelled) u();
      else off = u;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, [qc]);
  return q.data ?? [];
}

/** Small "downloading" chip for the sidebar or top bar: count and overall percent; opens the downloads on the Models screen. */
export function DownloadsIndicator({ className }: { className?: string }) {
  const active = activeDownloads(useDownloads());
  if (active.length === 0) return null;
  const pct = overallPercent(active);
  return (
    <Link
      to="/models#downloads"
      aria-label={`${active.length} ${active.length === 1 ? "download" : "downloads"} in progress, ${pct} percent. Open the Models screen.`}
      className={cx("flex min-h-10 items-center gap-2 rounded-lg border border-stone-800 bg-stone-950 px-2.5 text-[13px] text-stone-200 no-underline hover:border-ember-500", className)}
    >
      <Download size={16} aria-hidden="true" className="shrink-0 text-ember-500" />
      <span className="min-w-0 flex-1 truncate">
        {active.length} {active.length === 1 ? "download" : "downloads"}
      </span>
      <span className="text-text-secondary">{pct}%</span>
    </Link>
  );
}

interface Ready {
  key: string;
  modelId: string;
  name: string;
}

/** A quiet toast when a download finishes: "Qwen4 35B is ready · Start chat". Mounted once, on every screen. */
export function DownloadToasts() {
  const navigate = useNavigate();
  const items = useDownloads();
  const catalog = useQuery({ queryKey: ["catalog"], queryFn: getCatalog });
  const seen = useRef<Map<string, string> | null>(null);
  const [toasts, setToasts] = useState<Ready[]>([]);

  useEffect(() => {
    const prev = seen.current;
    const next = new Map(items.map((d) => [d.id, d.state] as const));
    if (prev) {
      const fresh = items.filter((d) => d.state === "done" && prev.has(d.id) && prev.get(d.id) !== "done");
      if (fresh.length > 0) {
        setToasts((t) => [
          ...t,
          ...fresh.map((d) => ({ key: `${d.id}:${Date.now()}`, modelId: d.modelId, name: catalog.data?.find((m) => m.id === d.modelId)?.name ?? d.modelId })),
        ]);
      }
    }
    seen.current = next;
  }, [items, catalog.data]);

  useEffect(() => {
    if (toasts.length === 0) return;
    const timer = setTimeout(() => setToasts((t) => t.slice(1)), 12_000);
    return () => clearTimeout(timer);
  }, [toasts]);

  if (toasts.length === 0) return null;
  const close = (key: string) => setToasts((t) => t.filter((x) => x.key !== key));

  async function chat(t: Ready) {
    close(t.key);
    try {
      const local = (await listLocalModels()).find((m) => !!m.catalogId && (m.catalogId === t.modelId || (!m.catalogId.includes("/") && shortId(t.modelId) === m.catalogId)));
      await startServer(local?.id);
    } catch {
      // The chat screen shows a plain message if the AI can't start.
    }
    void navigate("/chat");
  }

  return (
    <div className="pointer-events-none fixed bottom-4 right-4 z-50 flex max-w-[calc(100vw-2rem)] flex-col gap-2">
      {toasts.map((t) => (
        <div key={t.key} role="status" className="pointer-events-auto flex items-center gap-3 rounded-xl border border-stone-700 bg-stone-900 px-4 py-3 text-stone-50 shadow-lg">
          <span>{t.name} is ready</span>
          <Button size="sm" variant="primary" onClick={() => void chat(t)}>
            Start chat
          </Button>
          <button type="button" aria-label="Dismiss" onClick={() => close(t.key)} className="cursor-pointer border-0 bg-transparent p-1 text-text-secondary hover:text-stone-50">
            <X size={14} aria-hidden="true" />
          </button>
        </div>
      ))}
    </div>
  );
}
