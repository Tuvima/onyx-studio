import { useEffect, useMemo, useState } from "react";
import { Link, useLocation, useNavigate } from "react-router";
import { useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { Download, Link2, Search } from "lucide-react";
import {
  acceptCommunityWarning,
  cancelDownload,
  checkModelUpdates,
  deleteModel,
  getCommunityWarning,
  getModelUpdates,
  getTransportMode,
  onModelUpdates,
  updateModel,
  getCatalog,
  getFit,
  getHardwareReport,
  getLocations,
  getPairedHost,
  isMobile,
  getServerStatus,
  getSources,
  listDrives,
  listLocalModels,
  openFolder,
  pauseDownload,
  recommend,
  startDownload,
  startServer,
} from "../../lib/api";
import type { Ability } from "../../lib/api";
import { Badge, Button, Dialog, EmptyState, ErrorState, cx, formatBytes, toShownError, useDownloads } from "../../components";
import type { ShownError } from "../../components";
import { ABILITY_HELP, ABILITY_LABELS, buildRows, matchesSearch, passesQuick, sortRows, updateDownloadId } from "./modelRows";
import type { ModelRow, QuickFilter } from "./modelRows";
import { ModelDetail, Monogram } from "./ModelDetail";
import { parentFolder } from "./openFolder";
import { FoundModels } from "./FoundModels";
import { COMMUNITY_LABEL, HfSearch } from "./HfSearch";

/** Short fit wording for list rows. */
const FIT_SHORT = { "fits-gpu": "Full speed", "ram-help": "RAM help", "wont-run": "Won't run" } as const;

type Tab = "discover" | "mine";

/**
 * The home screen of a host: a list of models (Discover, On this PC) beside the selected model's page.
 * Below 900 px the list and the page stack: the list first, the model as its own view with a Back button.
 */
export function ModelsPage() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const { hash } = useLocation();
  const catalog = useQuery({ queryKey: ["catalog"], queryFn: getCatalog });
  const local = useQuery({ queryKey: ["local-models"], queryFn: listLocalModels });
  const sources = useQuery({ queryKey: ["sources"], queryFn: getSources });
  const status = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus });
  const locations = useQuery({ queryKey: ["locations"], queryFn: getLocations });
  const drives = useQuery({ queryKey: ["drives"], queryFn: listDrives, staleTime: 60_000 });
  const report = useQuery({ queryKey: ["hardware-report"], queryFn: () => getHardwareReport(), staleTime: 60_000 });
  const downloads = useDownloads();
  // P37: newer versions of downloaded models (checked once a day, and on "Check for new versions").
  const updates = useQuery({ queryKey: ["model-updates"], queryFn: getModelUpdates, staleTime: 60_000 });
  const warning = useQuery({ queryKey: ["community-warning"], queryFn: getCommunityWarning });
  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    void onModelUpdates((u) => {
      qc.setQueryData(["model-updates"], u);
      void qc.invalidateQueries({ queryKey: ["local-models"] });
    }).then((unsub) => {
      if (cancelled) unsub();
      else off = unsub;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, [qc]);
  // The engine's own pick for this PC (no goals): "Best fit for this PC", and the version each model starts on.
  const best = useQuery({ queryKey: ["recommend", []], queryFn: () => recommend([]), staleTime: 60_000 });
  const fitQueries = useQueries({
    queries: (catalog.data ?? []).map((m) => ({ queryKey: ["fit", m.id], queryFn: () => getFit(m.id), staleTime: 60_000 })),
  });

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
        downloads,
        fits,
        sources: sources.data ?? { onyxPicks: true, basaltOfficial: true, community: true, addedByMe: true },
        status: status.data,
        bestId: best.data?.[0]?.modelId ?? null,
        updates: updates.data?.updates ?? [],
      }),
    [catalog.data, local.data, downloads, fits, sources.data, status.data, best.data, updates.data],
  );

  const [tab, setTab] = useState<Tab>("discover");
  const [query, setQuery] = useState("");
  const [quick, setQuick] = useState<QuickFilter>({ features: [], fitsOnly: false });
  const [picked, setPicked] = useState<string | null>(null);
  const [detailOpen, setDetailOpen] = useState(false);
  // Phone: the models live on the paired PC; downloads start there.
  const phone = isMobile();
  const paired = useQuery({ queryKey: ["paired-host"], queryFn: getPairedHost, enabled: phone });
  const [packs, setPacks] = useState<Record<string, string>>({});
  const [error, setError] = useState<ShownError | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<ModelRow | null>(null);
  // P37: the first download of a community upload asks once.
  const [askCommunity, setAskCommunity] = useState<ModelRow | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const mine = (r: ModelRow) => r.local !== null || r.state === "downloading" || r.state === "paused";
  const shown = useMemo(
    () => sortRows(allRows.filter((r) => (tab === "mine" ? mine(r) : true) && passesQuick(r, quick) && matchesSearch(r, query)), "best"),
    [allRows, tab, quick, query],
  );

  // Nothing picked yet: the best fit for this PC (or the first model).
  const selected = allRows.find((r) => r.id === picked) ?? allRows.find((r) => r.best) ?? shown[0] ?? null;

  // The downloads indicator opens "#downloads": show the model that is downloading.
  useEffect(() => {
    if (hash !== "#downloads") return;
    const active = allRows.find((r) => r.state === "downloading" || r.state === "paused");
    if (active) {
      setPicked(active.id);
      setDetailOpen(true);
    }
  }, [hash, allRows]);

  const refresh = () => {
    void qc.invalidateQueries({ queryKey: ["downloads"] });
    void qc.invalidateQueries({ queryKey: ["local-models"] });
    void qc.invalidateQueries({ queryKey: ["server-status"] });
  };
  const fail = (e: unknown) => setError(toShownError(e));

  const packFor = (r: ModelRow) => packs[r.id] ?? best.data?.find((b) => b.modelId === r.id)?.pack.file ?? r.packFile ?? "";
  const download = useMutation({ mutationFn: (r: ModelRow) => startDownload(r.id, packFor(r)), onSuccess: refresh, onError: fail });
  const askOrDownload = (r: ModelRow) => (r.source === "community" && warning.data === false ? setAskCommunity(r) : download.mutate(r));
  const accept = useMutation({
    mutationFn: async (r: ModelRow) => {
      await acceptCommunityWarning();
      await qc.invalidateQueries({ queryKey: ["community-warning"] });
      await startDownload(r.id, packFor(r));
    },
    onSuccess: () => {
      setAskCommunity(null);
      refresh();
    },
    onError: (e) => {
      setAskCommunity(null);
      fail(e);
    },
  });
  const update = useMutation({
    mutationFn: (r: ModelRow) => updateModel(r.id),
    onSuccess: (u) => {
      qc.setQueryData(["model-updates"], u);
      refresh();
    },
    onError: fail,
  });
  const recheck = useMutation({ mutationFn: checkModelUpdates, onSuccess: (u) => qc.setQueryData(["model-updates"], u), onError: fail });
  // Searching Hugging Face, updates and clean-up belong to the PC that holds the models.
  const hostHere = !phone && getTransportMode() === "local";
  const pause = useMutation({ mutationFn: (r: ModelRow) => pauseDownload(r.download?.id ?? ""), onSuccess: refresh, onError: fail });
  const cancel = useMutation({ mutationFn: (r: ModelRow) => cancelDownload(r.download?.id ?? ""), onSuccess: refresh, onError: fail });
  const startChat = useMutation({
    mutationFn: (r: ModelRow) => startServer(r.local?.id),
    onSuccess: () => {
      refresh();
      void navigate("/chat");
    },
    onError: fail,
  });
  const remove = useMutation({
    mutationFn: (r: ModelRow) => deleteModel(r.local?.id ?? "", r.local?.adopted === true),
    onSuccess: () => {
      setConfirmDelete(null);
      refresh();
    },
    onError: (e) => {
      setConfirmDelete(null);
      fail(e);
    },
  });

  const modelsFolder = locations.data?.models ?? "";
  const drive = (drives.data ?? []).filter((d) => modelsFolder.toLowerCase().startsWith(d.mount.toLowerCase())).sort((a, b) => b.mount.length - a.mount.length)[0];
  const loading = catalog.isLoading || local.isLoading;
  const loadError = catalog.error ?? local.error;
  const busy = download.isPending || pause.isPending || startChat.isPending;
  const nothingYet = !loading && (local.data ?? []).length === 0 && !allRows.some(mine);

  function select(r: ModelRow) {
    setPicked(r.id);
    setDetailOpen(true);
  }

  const detail = selected ? (
    <ModelDetail
      row={selected}
      report={report.data}
      drive={drive}
      packFile={packFor(selected)}
      onPack={(file) => setPacks({ ...packs, [selected.id]: file })}
      busy={busy}
      onDownload={() => askOrDownload(selected)}
      onUpdate={() => update.mutate(selected)}
      updateDownload={selected.update ? (downloads.find((d) => d.id === updateDownloadId(selected.update as NonNullable<typeof selected.update>)) ?? null) : null}
      onPause={() => pause.mutate(selected)}
      onCancel={() => cancel.mutate(selected)}
      onStartChat={() => startChat.mutate(selected)}
      onDelete={() => setConfirmDelete(selected)}
      onOpenFolder={async () => {
        const path = selected.local ? parentFolder(selected.local.path) : "";
        try {
          await openFolder(path);
        } catch (e) {
          setNote(toShownError(e).message || `This model is in: ${path}`);
        }
      }}
      onBack={() => setDetailOpen(false)}
    />
  ) : (
    <EmptyState title="Pick a model" description="Choose one from the list to see what it can do and how well it runs on this PC." />
  );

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
    <section className="flex h-full min-h-0 flex-col min-[900px]:flex-row">
      {/* The list (always on wide screens; the first view on narrow ones) */}
      <div className={cx("flex min-h-0 w-full flex-col border-stone-850 min-[900px]:w-[360px] min-[900px]:shrink-0 min-[900px]:border-r", detailOpen && "max-[899px]:hidden")}>
        <header className="flex flex-col gap-3 p-4 pb-2">
          <div className="flex items-center justify-between gap-3">
            <h1 className="m-0 text-[24px] font-semibold leading-tight text-stone-50">Models</h1>
            {phone ? null : (
              <Link to="/settings?tab=sources" className="inline-flex min-h-9 items-center gap-1.5 text-[13px] text-text-secondary no-underline hover:text-stone-50">
                <Link2 size={14} aria-hidden="true" />
                Add from a link
              </Link>
            )}
          </div>
          <div role="tablist" aria-label="Models" className="flex gap-1 rounded-lg bg-stone-900 p-1">
            {(["discover", "mine"] as const).map((t) => (
              <button
                key={t}
                type="button"
                role="tab"
                aria-selected={tab === t}
                onClick={() => setTab(t)}
                className={cx("min-h-9 flex-1 cursor-pointer rounded-md border-0 text-[13px]", tab === t ? "bg-stone-800 font-semibold text-stone-50" : "bg-transparent text-text-secondary hover:text-stone-50")}
              >
                {t === "discover" ? "Discover" : `On this PC · ${allRows.filter(mine).length}`}
              </button>
            ))}
          </div>
          <div className="relative">
            <label htmlFor="model-search" className="sr-only">
              Search models
            </label>
            <Search size={16} aria-hidden="true" className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-text-secondary" />
            <input
              id="model-search"
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search models or makers"
              className="min-h-10 w-full rounded-lg border border-stone-800 bg-stone-900 pl-9 pr-3.5 text-stone-50"
            />
          </div>
          <div role="group" aria-label="Filter by what a model can do" className="flex flex-wrap gap-1.5">
            <Chip on={quick.fitsOnly} onClick={() => setQuick({ ...quick, fitsOnly: !quick.fitsOnly })}>
              Fits my PC
            </Chip>
            {(Object.keys(ABILITY_LABELS) as Ability[])
              .filter((a) => a !== "text")
              .map((a) => (
                <Chip key={a} title={ABILITY_HELP[a]} on={quick.features.includes(a)} onClick={() => setQuick({ ...quick, features: quick.features.includes(a) ? quick.features.filter((x) => x !== a) : [...quick.features, a] })}>
                  {ABILITY_LABELS[a]}
                </Chip>
              ))}
          </div>
        </header>

        {error ? (
          <div className="px-4 pb-2">
            <ErrorState message={error.message} details={error.details} fixLabel={error.fix ?? "OK"} onFix={() => setError(null)} />
          </div>
        ) : null}
        <FoundModels />
        {hostHere && tab === "discover" ? <HfSearch query={query} onOpen={(id) => { setPicked(id); setDetailOpen(true); }} /> : null}
        {hostHere && tab === "mine" ? (
          <div className="flex items-center gap-3 px-4 pb-2">
            <Button size="sm" variant="ghost" disabled={recheck.isPending} onClick={() => recheck.mutate()}>
              {recheck.isPending ? "Checking Hugging Face…" : "Check for new versions"}
            </Button>
            {updates.data?.checkedAt ? <span className="text-xs text-text-secondary">Last checked {new Date(updates.data.checkedAt * 1000).toLocaleDateString("en-US", { month: "short", day: "numeric" })}. Checked once a day.</span> : null}
          </div>
        ) : null}
        {hostHere && (updates.data?.updates.length ?? 0) > 0 ? (
          <p role="status" className="mx-4 mb-2 rounded-lg bg-stone-900 p-3 text-stone-50">
            {updates.data?.updates.length === 1 ? "A new version of 1 model is out." : `New versions of ${updates.data?.updates.length} models are out.`} Open the model and press Update.
          </p>
        ) : null}
        {note ? (
          <p role="status" className="mx-4 mb-2 rounded-lg bg-stone-900 p-3 text-text-secondary">
            {note}
          </p>
        ) : null}

        <div className="min-h-0 flex-1 overflow-auto px-2 pb-4">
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
            <p className="m-0 p-4 text-text-secondary" aria-busy="true">
              Loading models…
            </p>
          ) : shown.length === 0 ? (
            <EmptyState
              title={tab === "mine" && allRows.every((r) => !mine(r)) ? "Nothing on this PC yet" : "No models match"}
              description={tab === "mine" && allRows.every((r) => !mine(r)) ? "Download one from Discover and it shows up here." : "Try clearing the search or the filters."}
              action={
                <Button
                  onClick={() => {
                    setQuery("");
                    setQuick({ features: [], fitsOnly: false });
                    if (allRows.every((r) => !mine(r))) setTab("discover");
                  }}
                >
                  {tab === "mine" && allRows.every((r) => !mine(r)) ? "Browse models" : "Clear filters"}
                </Button>
              }
            />
          ) : (
            <ul aria-label="Models list" className="m-0 flex list-none flex-col gap-0.5 p-0">
              {shown.map((r) => (
                <li key={r.id}>
                  <button
                    type="button"
                    aria-current={selected?.id === r.id ? "true" : undefined}
                    onClick={() => select(r)}
                    className={cx(
                      "flex w-full cursor-pointer items-center gap-3 rounded-xl border px-3 py-2.5 text-left text-inherit",
                      selected?.id === r.id ? "border-stone-700 bg-stone-900" : "border-transparent bg-transparent hover:bg-stone-900/60",
                    )}
                  >
                    <Monogram name={r.maker || r.name} best={r.best} />
                    <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                      <span className="flex items-center gap-2">
                        <span title={r.name} className="truncate font-semibold text-stone-50">{r.name}</span>
                        {r.best ? <Badge tone="ember">Best fit</Badge> : null}
                        {r.local?.adopted ? <Badge tone="neutral">Yours</Badge> : null}
                        {r.update ? <Badge tone="ember">Update</Badge> : null}
                        {r.source === "community" ? <Badge tone="warn">Community</Badge> : null}
                      </span>
                      <span className="truncate text-xs text-text-secondary">{r.source === "community" ? `By ${r.maker}${r.catalog?.description ? ` · ${r.catalog.description}` : ""}` : r.catalog?.description || r.maker}</span>
                      <span className="flex flex-wrap items-center gap-x-2 text-xs text-text-secondary">
                        <span>{r.bytes > 0 ? formatBytes(r.bytes) : "size unknown"}</span>
                        <span className={r.fit === "wont-run" ? "text-error" : r.fit === "ram-help" ? "text-ember-300" : r.fit ? "text-ok" : ""}>
                          {r.fit ? `${FIT_SHORT[r.fit]}` : "Checking…"}
                        </span>
                        {r.local ? <span className="text-stone-200">● Downloaded</span> : null}
                        {r.state === "downloading" ? <span className="text-ember-300">{r.percent ?? 0}%</span> : null}
                        {r.state === "paused" ? <span>Paused</span> : null}
                      </span>
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>

      {/* The selected model */}
      <div className={cx("min-h-0 min-w-0 flex-1 overflow-auto", !detailOpen && "max-[899px]:hidden")}>
        {nothingYet && selected ? (
          <div className="mx-5 mt-5 rounded-xl border border-ember-500 bg-stone-900 p-4 md:mx-7 md:mt-7">
            <div className="flex items-start gap-3">
              <Download size={20} aria-hidden="true" className="mt-0.5 shrink-0 text-ember-500" />
              <div className="flex flex-col gap-1">
                <h2 className="m-0 text-base font-semibold text-stone-50">Pick a model to start chatting</h2>
                <p className="m-0 text-text-secondary">
                  Models run on this PC, so nothing leaves it. {selected.best ? "The one marked “Best fit for this PC” is selected for you. " : ""}
                  You can keep using Onyx Studio while it downloads.
                </p>
              </div>
            </div>
          </div>
        ) : null}
        {detail}
      </div>

      <Dialog
        open={askCommunity !== null}
        onClose={() => setAskCommunity(null)}
        title="This is a community upload"
        description="This model was shared by someone else on Hugging Face. Onyx Studio hasn't checked it. It will still check that the files arrive complete and match what Hugging Face lists, but it can't tell you what the model does or whether its maker is trustworthy. Only download models from people you trust. You'll only be asked this once."
        footer={
          <>
            <Button variant="ghost" onClick={() => setAskCommunity(null)}>
              Not now
            </Button>
            <Button variant="primary" disabled={accept.isPending} onClick={() => askCommunity && accept.mutate(askCommunity)}>
              I understand · Download
            </Button>
          </>
        }
      >
        <p className="m-0 text-text-secondary">{askCommunity ? `${askCommunity.name} · ${COMMUNITY_LABEL}` : null}</p>
      </Dialog>
      <Dialog
        open={confirmDelete !== null}
        onClose={() => setConfirmDelete(null)}
        title={`Delete ${confirmDelete?.name ?? "this model"}?`}
        description={
          confirmDelete?.local?.adopted
            ? `This deletes the file from your disk. It's a model you added yourself (${formatBytes(confirmDelete.bytes)}), so Onyx Studio can't download it again.`
            : `This removes the ${confirmDelete ? formatBytes(confirmDelete.bytes) : ""} file from your computer. You can download it again later.`
        }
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

function Chip({ on, onClick, title, children }: { on: boolean; onClick: () => void; title?: string; children: React.ReactNode }) {
  return (
    <button
      type="button"
      title={title}
      aria-pressed={on}
      onClick={onClick}
      className={cx("min-h-8 cursor-pointer rounded-full border px-3 text-xs", on ? "border-ember-500 bg-ember-500 font-semibold text-stone-950" : "border-stone-700 bg-transparent text-stone-200 hover:bg-stone-900")}
    >
      {children}
    </button>
  );
}
