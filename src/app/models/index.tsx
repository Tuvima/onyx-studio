import { useEffect, useMemo, useState } from "react";
import { Link } from "react-router";
import { useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Download, Link2, MoreHorizontal, Pause, Search } from "lucide-react";
import {
  cancelDownload,
  deleteModel,
  getCatalog,
  getFit,
  getLocations,
  getPairedHost,
  getServerStatus,
  getSources,
  listDownloads,
  isMobile,
  listDrives,
  listLocalModels,
  onDownload,
  pauseDownload,
  startDownload,
  startServer,
} from "../../lib/api";
import type { DownloadItem } from "../../lib/api";
import { Badge, Button, Dialog, EmptyState, ErrorState, Menu, Progress, cx, formatBytes, toShownError } from "../../components";
import type { ShownError } from "../../components";
import {
  ABILITY_LABELS,
  FILTER_GROUPS,
  FIT_LABELS,
  SORT_LABELS,
  SOURCE_LABELS,
  buildRows,
  countFor,
  matchesSearch,
  passesFilters,
  sortRows,
} from "./modelRows";
import type { FilterOff, ModelRow, SortKey } from "./modelRows";
import { parentFolder } from "./openFolder";
import { openFolder } from "../../lib/api";

const SOURCE_TONE = { "onyx-pick": "ember", "basalt-official": "neutral", community: "neutral", "added-by-me": "neutral" } as const;
const FIT_TONE = { "fits-gpu": "ok", "ram-help": "warn", "wont-run": "error" } as const;

export function ModelsPage() {
  const qc = useQueryClient();
  const catalog = useQuery({ queryKey: ["catalog"], queryFn: getCatalog });
  const local = useQuery({ queryKey: ["local-models"], queryFn: listLocalModels });
  const sources = useQuery({ queryKey: ["sources"], queryFn: getSources });
  const status = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus });
  const locations = useQuery({ queryKey: ["locations"], queryFn: getLocations });
  const drives = useQuery({ queryKey: ["drives"], queryFn: listDrives, staleTime: 60_000 });
  const downloads = useQuery({
    queryKey: ["downloads"],
    queryFn: listDownloads,
    // Downloads also push events; polling keeps the numbers moving if an event is missed.
    refetchInterval: (q) => ((q.state.data ?? []).some((d) => d.state === "downloading" || d.state === "verifying" || d.state === "queued") ? 1500 : false),
  });
  // Phone: the models live on the paired PC; downloads start there. Nothing is read from or written to the phone.
  const phone = isMobile();
  const paired = useQuery({ queryKey: ["paired-host"], queryFn: getPairedHost, enabled: phone });
  const [showFilters, setShowFilters] = useState(!phone);
  const fitQueries = useQueries({
    queries: (catalog.data ?? []).map((m) => ({ queryKey: ["fit", m.id], queryFn: () => getFit(m.id), staleTime: 60_000 })),
  });

  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    void onDownload((d: DownloadItem) => {
      qc.setQueryData<DownloadItem[]>(["downloads"], (old = []) => (old.some((x) => x.id === d.id) ? old.map((x) => (x.id === d.id ? d : x)) : [...old, d]));
      if (d.state === "done") {
        void qc.invalidateQueries({ queryKey: ["local-models"] });
      }
    }).then((u) => {
      if (cancelled) u();
      else off = u;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, [qc]);

  const fits = useMemo(() => {
    const out: Record<string, (typeof fitQueries)[number]["data"]> = {};
    (catalog.data ?? []).forEach((m, i) => {
      out[m.id] = fitQueries[i]?.data;
    });
    return out;
    // fitQueries is a fresh array each render; its data identity is what matters
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [catalog.data, ...fitQueries.map((q) => q.data)]);

  const allRows = useMemo(
    () =>
      buildRows({
        catalog: catalog.data ?? [],
        local: local.data ?? [],
        downloads: downloads.data ?? [],
        fits,
        sources: sources.data ?? { onyxPicks: true, basaltOfficial: true, community: true, addedByMe: true },
        status: status.data,
      }),
    [catalog.data, local.data, downloads.data, fits, sources.data, status.data],
  );

  const [off, setOff] = useState<FilterOff>({});
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<SortKey>("best");
  const [error, setError] = useState<ShownError | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<ModelRow | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const rows = useMemo(() => sortRows(allRows.filter((r) => passesFilters(r, off) && matchesSearch(r, query)), sort), [allRows, off, query, sort]);

  const refresh = () => {
    void qc.invalidateQueries({ queryKey: ["downloads"] });
    void qc.invalidateQueries({ queryKey: ["local-models"] });
    void qc.invalidateQueries({ queryKey: ["server-status"] });
  };
  const fail = (e: unknown) => setError(toShownError(e));

  const download = useMutation({ mutationFn: (r: ModelRow) => startDownload(r.id, r.packFile ?? ""), onSuccess: refresh, onError: fail });
  const pause = useMutation({ mutationFn: (r: ModelRow) => pauseDownload(r.download?.id ?? ""), onSuccess: refresh, onError: fail });
  const cancel = useMutation({ mutationFn: (r: ModelRow) => cancelDownload(r.download?.id ?? ""), onSuccess: refresh, onError: fail });
  const load = useMutation({ mutationFn: (r: ModelRow) => startServer(r.local?.id), onSuccess: refresh, onError: fail });
  const remove = useMutation({
    mutationFn: (r: ModelRow) => deleteModel(r.local?.id ?? ""),
    onSuccess: () => {
      setConfirmDelete(null);
      refresh();
    },
    onError: (e) => {
      setConfirmDelete(null);
      fail(e);
    },
  });

  const usedBytes = (local.data ?? []).reduce((sum, m) => sum + m.size, 0);
  const modelsFolder = locations.data?.models ?? "";
  const drive = (drives.data ?? []).filter((d) => modelsFolder.toLowerCase().startsWith(d.mount.toLowerCase())).sort((a, b) => b.mount.length - a.mount.length)[0];
  const subtitle = phone
    ? paired.data
      ? `Downloads go to ${paired.data.hostName}`
      : ""
    : [
    drive ? `Drive ${drive.mount.replace(/[\\/]+$/, "")}` : null,
    `${formatBytes(usedBytes)} used by models`,
    drive ? `${formatBytes(drive.freeBytes)} free` : null,
  ]
        .filter(Boolean)
        .join(" · ");

  const loading = catalog.isLoading || local.isLoading;
  const loadError = catalog.error ?? local.error;

  if (phone && paired.isSuccess && paired.data === null) {
    return (
      <section className="flex flex-col gap-4 p-4">
        <h1 className="m-0 text-[28px] font-semibold leading-tight text-stone-50">Models</h1>
        <EmptyState
          title="Connect to your PC to see models"
          description="Models are downloaded and run on your PC. Connect to your home Wi-Fi and pair this phone with it to browse them and start downloads."
          action={
            <Link to="/connect" className="text-ember-400">
              Connect to your PC
            </Link>
          }
        />
      </section>
    );
  }

  return (
    <section className={cx("flex flex-col gap-4", phone ? "p-4" : "p-5 md:p-7")}>
      <header className="flex flex-wrap items-end justify-between gap-4">
        <div className="flex flex-col gap-1.5">
          <h1 className="m-0 text-[28px] font-semibold leading-tight text-stone-50">Models</h1>
          <p className="m-0 text-text-secondary">{subtitle}</p>
        </div>
        {phone ? null : (
          <Link
            to="/settings?tab=sources"
            className="inline-flex min-h-[42px] items-center gap-2 rounded-lg border border-stone-700 px-4 text-stone-200 no-underline hover:bg-stone-850"
          >
            <Link2 size={16} aria-hidden="true" />
            Add from a link
          </Link>
        )}
      </header>

      {error ? <ErrorState message={error.message} details={error.details} fixLabel={error.fix ?? "OK"} onFix={() => setError(null)} /> : null}
      {note ? (
        <p role="status" className="m-0 rounded-lg bg-stone-900 p-3 text-text-secondary">
          {note}
        </p>
      ) : null}

      <div className="flex flex-wrap items-start gap-5">
        {phone ? (
          <Button variant="secondary" aria-expanded={showFilters} className="w-full" onClick={() => setShowFilters(!showFilters)}>
            {showFilters ? "Hide filters" : "Filters"}
          </Button>
        ) : null}
        <aside aria-label="Filters" className={cx("w-full flex-col gap-4 md:w-[210px] md:shrink-0", showFilters ? "flex" : "hidden")}>
          {FILTER_GROUPS.map((g) => (
            <fieldset key={g.id} className="m-0 flex min-w-0 flex-col gap-0.5 border-0 p-0">
              <legend className="pb-1.5 text-xs font-semibold text-text-secondary">{g.title}</legend>
              <div className="flex flex-wrap gap-x-2 md:flex-col">
                {g.options.map((o) => {
                  const key = `${g.id}:${o.id}`;
                  const on = !off[key];
                  return (
                    <button
                      key={key}
                      type="button"
                      aria-pressed={on}
                      onClick={() => setOff({ ...off, [key]: on })}
                      className="flex min-h-9 cursor-pointer items-center gap-2.5 rounded-md border-0 bg-transparent px-2 text-left text-stone-200 hover:bg-stone-900"
                    >
                      <span
                        aria-hidden="true"
                        className={cx("flex h-4 w-4 shrink-0 items-center justify-center rounded border-2", on ? "border-ember-500 bg-ember-500" : "border-stone-500")}
                      >
                        {on ? <Check size={10} strokeWidth={4} className="text-stone-950" /> : null}
                      </span>
                      <span className="flex-1">{o.label}</span>
                      <span className="text-xs text-text-secondary">{countFor(allRows, o)}</span>
                    </button>
                  );
                })}
              </div>
            </fieldset>
          ))}
        </aside>

        <div className="flex min-w-0 flex-1 basis-[420px] flex-col gap-3">
          <div className="flex flex-wrap gap-2.5">
            <div className="relative min-w-[220px] flex-1">
              <label htmlFor="model-search" className="sr-only">
                Search models
              </label>
              <Search size={16} aria-hidden="true" className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-text-secondary" />
              <input
                id="model-search"
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Search models, makers or Hugging Face"
                className="min-h-[42px] w-full rounded-lg border border-stone-800 bg-stone-900 pl-9 pr-3.5 text-stone-50"
              />
            </div>
            <Menu
              label={`Sort: ${SORT_LABELS[sort]}`}
              ariaLabel="Sort models"
              align="right"
              triggerClassName="min-h-[42px] rounded-lg border border-stone-800 bg-stone-900 px-3.5 text-stone-200"
              items={(Object.keys(SORT_LABELS) as SortKey[]).map((k) => ({ id: k, label: SORT_LABELS[k], checked: k === sort, onSelect: () => setSort(k) }))}
            />
          </div>

          {loadError ? (
            <ErrorState
              message={toShownError(loadError).message}
              details={toShownError(loadError).details}
              fixLabel="Try again"
              onFix={() => {
                void catalog.refetch();
                void local.refetch();
              }}
            />
          ) : loading ? (
            <div className="rounded-xl border border-stone-850 bg-stone-900 p-6 text-text-secondary" aria-busy="true">
              Loading models…
            </div>
          ) : rows.length === 0 ? (
            <div className="rounded-xl border border-stone-850 bg-stone-900">
              <EmptyState
                title={allRows.length === 0 ? "No models to show yet" : "No models match"}
                description={
                  allRows.length === 0
                    ? "Turn a model source on, or paste a Hugging Face link, and models will appear here."
                    : "Try clearing the search or ticking more filters."
                }
                action={
                  allRows.length === 0 ? (
                    <Link to="/settings?tab=sources" className="text-ember-400">
                      Open model sources
                    </Link>
                  ) : (
                    <Button
                      onClick={() => {
                        setOff({});
                        setQuery("");
                      }}
                    >
                      Clear filters
                    </Button>
                  )
                }
              />
            </div>
          ) : phone ? (
            <ul aria-label="Models" className="m-0 flex list-none flex-col gap-2.5 p-0">
              {rows.map((r) => (
                <PhoneModelCard
                  key={r.id}
                  row={r}
                  busy={download.isPending || pause.isPending || load.isPending}
                  onDownload={() => download.mutate(r)}
                  onPause={() => pause.mutate(r)}
                  onLoad={() => load.mutate(r)}
                  onCancel={() => cancel.mutate(r)}
                />
              ))}
            </ul>
          ) : (
            <div className="overflow-x-auto rounded-xl border border-stone-850 bg-stone-900">
              <table className="w-full min-w-[720px] border-collapse">
                <thead>
                  <tr className="text-left text-xs text-text-secondary">
                    <th scope="col" className="px-4 py-3 font-semibold">
                      Model
                    </th>
                    <th scope="col" className="px-2 py-3 font-semibold">
                      Can do
                    </th>
                    <th scope="col" className="px-2 py-3 font-semibold">
                      Size
                    </th>
                    <th scope="col" className="px-2 py-3 font-semibold">
                      On this PC
                    </th>
                    <th scope="col" className="px-4 py-3 text-right font-semibold">
                      <span className="sr-only">Action</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((r, i) => (
                    <ModelRowView
                      key={r.id}
                      row={r}
                      menuUp={rows.length > 3 && i >= rows.length - 2}
                      busy={download.isPending || pause.isPending || load.isPending}
                      onDownload={() => download.mutate(r)}
                      onPause={() => pause.mutate(r)}
                      onLoad={() => load.mutate(r)}
                      onCancel={() => cancel.mutate(r)}
                      onDelete={() => setConfirmDelete(r)}
                      onOpenFolder={async () => {
                        const path = r.local ? parentFolder(r.local.path) : "";
                        try {
                          await openFolder(path);
                        } catch (e) {
                          setNote(toShownError(e).message || `This model is in: ${path}`);
                        }
                      }}
                    />
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <p className="m-0 text-xs text-text-secondary">
            {phone ? "These models run on your PC. " : ""}Sizes are the published files on Hugging Face. Fit labels come from checking each model against this PC; ones marked "estimated" are guessed from the file size.
          </p>
        </div>
      </div>

      <Dialog
        open={confirmDelete !== null}
        onClose={() => setConfirmDelete(null)}
        title={`Delete ${confirmDelete?.name ?? "this model"}?`}
        description={`This removes the ${confirmDelete ? formatBytes(confirmDelete.bytes) : ""} file from your computer. You can download it again later.`}
        footer={
          <>
            <Button variant="ghost" onClick={() => setConfirmDelete(null)}>
              Keep it
            </Button>
            <Button variant="danger" disabled={remove.isPending} onClick={() => confirmDelete && remove.mutate(confirmDelete)}>
              Delete model
            </Button>
          </>
        }
      />
    </section>
  );
}

interface RowProps {
  row: ModelRow;
  /** Open the row menu upwards so the table's scroll area doesn't clip it. */
  menuUp: boolean;
  busy: boolean;
  onDownload: () => void;
  onPause: () => void;
  onLoad: () => void;
  onCancel: () => void;
  onDelete: () => void;
  onOpenFolder: () => void;
}

function ModelRowView({ row: r, menuUp, busy, onDownload, onPause, onLoad, onCancel, onDelete, onOpenFolder }: RowProps) {
  const menuItems = [
    ...(r.local ? [{ id: "folder", label: "Open folder", onSelect: onOpenFolder }] : []),
    ...(r.state === "downloading" || r.state === "paused" ? [{ id: "cancel", label: "Cancel download", onSelect: onCancel }] : []),
    ...(r.local ? [{ id: "delete", label: "Delete", danger: true, onSelect: onDelete }] : []),
  ];
  return (
    <tr className={cx("border-t border-stone-850 align-middle", r.state === "loaded" && "bg-stone-850/60")}>
      <td className="px-4 py-3">
        <div className="flex flex-col gap-1">
          <span className="flex flex-wrap items-center gap-2">
            <span className="font-semibold text-stone-50">{r.name}</span>
            <Badge tone={SOURCE_TONE[r.source]}>{SOURCE_LABELS[r.source]}</Badge>
          </span>
          <span className="text-xs text-text-secondary">{r.maker}</span>
          {r.state === "downloading" || r.state === "paused" ? (
            <Progress value={r.percent} label={`Downloading ${r.name}`} className="mt-1 max-w-[260px]" />
          ) : null}
          {r.state === "failed" ? <span className="text-xs text-error">{r.error ?? "The download stopped."}</span> : null}
        </div>
      </td>
      <td className="px-2 py-3 text-xs text-stone-200">{r.abilities.map((a) => ABILITY_LABELS[a]).join(" · ")}</td>
      <td className="whitespace-nowrap px-2 py-3">{r.bytes > 0 ? formatBytes(r.bytes) : "—"}</td>
      <td className="px-2 py-3">
        {r.fit ? (
          <Badge tone={FIT_TONE[r.fit]} icon={r.fit === "wont-run" ? <span aria-hidden="true">✕</span> : <Check size={12} aria-hidden="true" />}>
            {FIT_LABELS[r.fit]}
          </Badge>
        ) : (
          <span className="text-xs text-text-secondary">Checking…</span>
        )}
        {r.fit && r.fitEstimate ? <span className="mt-1 block text-[11px] text-text-secondary">estimated</span> : null}
      </td>
      <td className="px-4 py-3">
        <div className="flex items-center justify-end gap-2">
          <ActionButton row={r} busy={busy} onDownload={onDownload} onPause={onPause} onLoad={onLoad} />
          {menuItems.length > 0 ? (
            <Menu
              label={<MoreHorizontal size={18} aria-hidden="true" />}
              ariaLabel={`More for ${r.name}`}
              align="right"
              up={menuUp}
              triggerClassName="inline-flex h-9 w-9 items-center justify-center rounded-lg border border-stone-700 bg-transparent text-stone-200 hover:bg-stone-850"
              items={menuItems}
            />
          ) : null}
        </div>
      </td>
    </tr>
  );
}

function ActionButton({ row: r, busy, onDownload, onPause, onLoad }: Pick<RowProps, "row" | "busy" | "onDownload" | "onPause" | "onLoad">) {
  const base = "min-w-[104px] font-semibold";
  switch (r.state) {
    case "loaded":
      return (
        <Button variant="ghost" size="sm" className={base} disabled aria-label={`${r.name} is loaded`} leading={<Check size={14} aria-hidden="true" />}>
          Loaded
        </Button>
      );
    case "downloaded":
      return (
        <Button variant="ghost" size="sm" className={base} disabled={busy} aria-label={`Load ${r.name}`} onClick={onLoad}>
          Load
        </Button>
      );
    case "downloading":
      return (
        <Button variant="ghost" size="sm" className={base} aria-label={`Pause downloading ${r.name}`} onClick={onPause} leading={<Pause size={14} aria-hidden="true" />}>
          {r.percent ?? 0}% · Pause
        </Button>
      );
    case "paused":
      return (
        <Button variant="ghost" size="sm" className={base} disabled={busy} aria-label={`Resume downloading ${r.name}`} onClick={onDownload}>
          {r.percent ?? 0}% · Resume
        </Button>
      );
    case "failed":
      return (
        <Button variant="ghost" size="sm" className={base} disabled={busy} aria-label={`Try downloading ${r.name} again`} onClick={onDownload}>
          Try again
        </Button>
      );
    default:
      return (
        <Button
          variant={r.fit === "wont-run" ? "ghost" : "primary"}
          size="sm"
          className={base}
          disabled={busy || r.packFile === null}
          aria-label={`Download ${r.name}`}
          onClick={onDownload}
          leading={<Download size={14} aria-hidden="true" />}
        >
          Download
        </Button>
      );
  }
}

/** A model as a card, for phones: name, what it can do, size and fit, one action. Nothing here touches files. */
function PhoneModelCard({ row: r, busy, onDownload, onPause, onLoad, onCancel }: Pick<RowProps, "row" | "busy" | "onDownload" | "onPause" | "onLoad" | "onCancel">) {
  return (
    <li className={cx("flex flex-col gap-2.5 rounded-xl border border-stone-850 p-3.5", r.state === "loaded" ? "bg-stone-850/60" : "bg-stone-900")}>
      <div className="flex flex-wrap items-center gap-2">
        <span className="font-semibold text-stone-50">{r.name}</span>
        <Badge tone={SOURCE_TONE[r.source]}>{SOURCE_LABELS[r.source]}</Badge>
      </div>
      <span className="text-xs text-text-secondary">
        {r.maker} · {r.bytes > 0 ? formatBytes(r.bytes) : "size unknown"} · {r.abilities.map((a) => ABILITY_LABELS[a]).join(" · ")}
      </span>
      {r.fit ? (
        <span>
          <Badge tone={FIT_TONE[r.fit]} icon={r.fit === "wont-run" ? <span aria-hidden="true">✕</span> : <Check size={12} aria-hidden="true" />}>
            {FIT_LABELS[r.fit]}
          </Badge>
          {r.fitEstimate ? <span className="ml-2 text-[11px] text-text-secondary">estimated</span> : null}
        </span>
      ) : (
        <span className="text-xs text-text-secondary">Checking…</span>
      )}
      {r.state === "downloading" || r.state === "paused" ? <Progress value={r.percent} label={`Downloading ${r.name}`} /> : null}
      {r.state === "failed" ? <span className="text-xs text-error">{r.error ?? "The download stopped."}</span> : null}
      <div className="flex flex-wrap items-center gap-2">
        <ActionButton row={r} busy={busy} onDownload={onDownload} onPause={onPause} onLoad={onLoad} />
        {r.state === "downloading" || r.state === "paused" ? (
          <Button variant="ghost" size="sm" aria-label={`Cancel downloading ${r.name}`} onClick={onCancel}>
            Cancel
          </Button>
        ) : null}
      </div>
    </li>
  );
}
