import { useEffect, useMemo, useState } from "react";
import { Link, useLocation, useNavigate } from "react-router";
import { useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowUpDown, Download, Link2, Search, X } from "lucide-react";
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
  getPackFits,
  getPairedHost,
  isMobile,
  getServerStatus,
  getSources,
  listLocalModels,
  openFolder,
  pauseDownload,
  recommend,
  startDownload,
  startServer,
} from "../../lib/api";
import { Button, Dialog, EmptyState, ErrorState, Menu, cx, formatBytes, toShownError, useDownloads } from "../../components";
import type { ShownError } from "../../components";
import { TAB_LABELS, buildRows, copiesOf, copyOf, inTab, keptByFitFilter, onThisPc, updateDownloadId } from "./modelRows";
import type { ModelRow, ModelTab } from "./modelRows";
import { DEFAULT_FILTERS, SORT_OPTIONS, activePills, makersOf, passesFilters, sortBest, sortBy, sortChoice, sortFromChoice, useModelsView } from "./modelFilters";
import { budgetOf, hardwareLine } from "./fit";
import { SplitHandle } from "./SplitHandle";
import { ModelDetail } from "./ModelDetail";
import { ModelsList } from "./ModelsList";
import { FiltersButton, Pills } from "./FilterBar";
import { FilterSheet } from "./PhoneModels";
import { parentFolder } from "./openFolder";
import { FoundModels } from "./FoundModels";
import { COMMUNITY_LABEL, HfSearch } from "./HfSearch";

/** True from 900 px wide (the list and the page side by side). */
function useWide(): boolean {
  const phone = isMobile();
  const q = phone ? null : typeof window !== "undefined" && typeof window.matchMedia === "function" ? window.matchMedia("(min-width: 900px)") : null;
  const [wide, setWide] = useState(phone ? false : q ? q.matches : true);
  useEffect(() => {
    if (!q) return;
    const on = () => setWide(q.matches);
    q.addEventListener("change", on);
    return () => q.removeEventListener("change", on);
  }, [q]);
  return wide;
}

/**
 * The home screen of a host: a list of models (Recommended, Downloaded, Made by others) beside the selected model's page.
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
  const downloads = useDownloads();
  // P37: newer versions of downloaded models (checked once a day, and on "Check for new versions").
  const updates = useQuery({ queryKey: ["model-updates"], queryFn: getModelUpdates, staleTime: 60_000 });
  const warning = useQuery({ queryKey: ["community-warning"], queryFn: getCommunityWarning });
  // 0.9.1: the hardware every row is judged by at once (sizes only, never what is free this minute).
  const hardware = useQuery({ queryKey: ["hardware-report"], queryFn: () => getHardwareReport(), staleTime: 60_000 });
  const budget = useMemo(() => budgetOf(hardware.data), [hardware.data]);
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
        budget,
      }),
    [catalog.data, local.data, downloads, fits, sources.data, status.data, best.data, updates.data, budget],
  );

  const [query, setQuery] = useState("");
  const { filters, setFilters, sort, setSort, tab, setTab, fitOnly, setFitOnly, split, setSplit } = useModelsView();
  // "Made by others" showing only the copies of one model (from that model's page).
  const [copiesFor, setCopiesFor] = useState<string | null>(null);
  const [sheet, setSheet] = useState(false);
  const wide = useWide();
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

  const mine = onThisPc;
  // Models already on this PC always show, even when judged too big, so they can still be started or deleted.
  const copiesKey = tab === "others" ? copiesFor?.toLowerCase() ?? null : null;
  const shown = useMemo(() => {
    const kept = allRows.filter((r) => inTab(r, tab) && (!fitOnly || keptByFitFilter(r)) && (copiesKey === null || copyOf(r) === copiesKey) && passesFilters(r, filters, query));
    return sort ? sortBy(kept, sort) : sortBest(kept);
  }, [allRows, tab, fitOnly, copiesKey, filters, query, sort]);
  const makers = useMemo(() => makersOf(allRows), [allRows]);
  const shownCount = shown.length;
  const inThisTab = allRows.filter((r) => inTab(r, tab)).length;
  const clearFilters = () => {
    setQuery("");
    setFilters(DEFAULT_FILTERS);
    setCopiesFor(null);
  };
  const pickTab = (t: ModelTab) => {
    setTab(t);
    setCopiesFor(null);
  };

  // Nothing picked yet: the best fit for this PC (or the first model).
  const selected = allRows.find((r) => r.id === picked) ?? allRows.find((r) => r.best) ?? shown[0] ?? null;

  // The downloads indicator opens "#downloads": show the model that is downloading, once, then drop the hash so
  // that later progress updates (or picking another model) don't pull the choice back.
  const { pathname, search } = useLocation();
  const ready = !catalog.isLoading && !local.isLoading;
  useEffect(() => {
    if (hash !== "#downloads" || !ready) return;
    const active = allRows.find((r) => r.state === "downloading" || r.state === "paused");
    if (active) {
      setPicked(active.id);
      setDetailOpen(true);
    }
    void navigate({ pathname, search }, { replace: true });
  }, [hash, ready, allRows, navigate, pathname, search]);

  const refresh = () => {
    void qc.invalidateQueries({ queryKey: ["downloads"] });
    void qc.invalidateQueries({ queryKey: ["local-models"] });
    void qc.invalidateQueries({ queryKey: ["server-status"] });
  };
  const fail = (e: unknown) => setError(toShownError(e));

  // The version a model starts on: the person's pick, else the one recommended for this PC, else its first.
  const selectedFits = useQuery({ queryKey: ["pack-fits", selected?.id], queryFn: () => getPackFits(selected?.id ?? ""), enabled: !!selected?.catalog, staleTime: 60_000 });
  const packFor = (r: ModelRow) =>
    packs[r.id] ?? (r.id === selected?.id ? selectedFits.data?.find((f) => f.recommended && r.catalog?.packs.some((p) => p.file === f.file))?.file : undefined) ?? best.data?.find((b) => b.modelId === r.id)?.pack.file ?? r.packFile ?? "";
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
  const loading = catalog.isLoading || local.isLoading;
  const loadError = catalog.error ?? local.error;
  const busy = download.isPending || pause.isPending || startChat.isPending;
  const nothingYet = !loading && (local.data ?? []).length === 0 && !allRows.some(mine);

  const detail = selected ? (
    <ModelDetail
      row={selected}
      folder={modelsFolder}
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
      copies={copiesOf(allRows, selected.id).length}
      onShowCopies={() => {
        setTab("others");
        setCopiesFor(selected.id);
        setDetailOpen(false);
      }}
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

  const tabs = (
    <div role="group" aria-label="Show" className="flex gap-0.5 rounded-[9px] border border-stone-700 p-0.5">
      {(["recommended", "downloaded", "others"] as const).map((t) => (
        <button
          key={t}
          type="button"
          aria-pressed={tab === t}
          onClick={() => pickTab(t)}
          className={cx("h-7 min-w-0 flex-1 cursor-pointer truncate rounded-[7px] border-0 px-1.5 text-xs", tab === t ? "bg-stone-800 text-stone-50" : "bg-transparent text-text-secondary hover:text-stone-50")}
        >
          {t === "downloaded" && phone ? "On host" : TAB_LABELS[t]}
        </button>
      ))}
    </div>
  );
  const hwText = hardwareLine(hardware.data);
  const fitBox = (
    <div className="flex min-w-0 items-center gap-1.5">
      <input id="fit-only" type="checkbox" checked={fitOnly} onChange={(e) => setFitOnly(e.target.checked)} className="m-0 size-3.5 shrink-0 accent-ember-500" />
      <label htmlFor="fit-only" className="shrink-0 cursor-pointer text-xs text-stone-200">
        {phone ? "Only models your PC can run" : "Only models this PC can run"}
      </label>
      <span className="flex-1" />
      {hwText ? <span className="min-w-0 truncate text-[11px] text-text-secondary">{hwText}</span> : null}
    </div>
  );
  const copiesName = copiesKey ? (allRows.find((r) => r.id.toLowerCase() === copiesKey)?.name ?? copiesFor) : null;
  const nothingMine = tab === "downloaded" && allRows.every((r) => !mine(r));
  const extras = (
    <>
      {error ? (
        <div className="px-4 pb-2">
          <ErrorState message={error.message} details={error.details} fixLabel={error.fix ?? "OK"} onFix={() => setError(null)} />
        </div>
      ) : null}
      {hostHere ? <FoundModels part="found" /> : null}
      {hostHere && tab === "downloaded" ? (
        <div className="flex items-center gap-3 px-4 pb-2">
          <Button size="sm" variant="ghost" disabled={recheck.isPending} onClick={() => recheck.mutate()}>
            {recheck.isPending ? "Checking Hugging Face…" : "Check for updates"}
          </Button>
          {updates.data?.checkedAt ? <span className="text-xs text-text-secondary">Last checked {new Date(updates.data.checkedAt * 1000).toLocaleDateString("en-US", { month: "short", day: "numeric" })}. Checked once a day.</span> : null}
        </div>
      ) : null}
      {hostHere && (updates.data?.updates.length ?? 0) > 0 ? (
        <p role="status" className="mx-4 mb-2 rounded-lg bg-stone-900 p-3 text-stone-50">
          {updates.data?.updates.length === 1 ? "An update for 1 model is out." : `Updates for ${updates.data?.updates.length} models are out.`} Open the model and press Update.
        </p>
      ) : null}
      {note ? (
        <p role="status" className="mx-4 mb-2 rounded-lg bg-stone-900 p-3 text-text-secondary">
          {note}
        </p>
      ) : null}
    </>
  );
  const listBody = loadError ? (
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
      title={nothingMine ? "Nothing on this PC yet" : "No models match"}
      description={
        nothingMine
          ? "Download one from Recommended and it shows up here."
          : fitOnly && inThisTab > 0
            ? "Try clearing the search or the filters, or untick “Only models this PC can run”."
            : "Try clearing the search or the filters."
      }
      action={
        <Button
          onClick={() => {
            clearFilters();
            if (nothingMine) pickTab("recommended");
          }}
        >
          {nothingMine ? "Browse models" : "Clear filters"}
        </Button>
      }
    />
  ) : (
    <ModelsList
      rows={shown}
      selectedId={selected?.id ?? null}
      onSelect={(id) => {
        setPicked(id);
        setDetailOpen(true);
      }}
      catalog={catalog.data ?? []}
    />
  );
  const pills = activePills(filters, query);
  const sortLabel = SORT_OPTIONS.find((o) => o.id === sortChoice(sort))?.label ?? "";

  return (
    <section className="flex h-full min-h-0 flex-col min-[900px]:flex-row">
      {/* The list (always on wide screens; the first view on narrow ones) */}
      <div
        style={wide ? { width: split, maxWidth: "calc(100% - 360px)" } : undefined}
        className={cx("flex min-h-0 w-full min-w-0 flex-col min-[900px]:shrink-0", detailOpen && "max-[899px]:hidden")}
      >
        <header className="flex flex-col gap-2.5 px-3.5 pb-2 pt-3.5">
          <h1 className="sr-only">Models</h1>
          <div className="flex min-w-0 items-center gap-1.5">
            <div className={cx("flex min-w-0 flex-1 items-center gap-2 rounded-[9px] border border-stone-700 bg-stone-900 px-2.5", wide ? "h-[34px]" : "h-11")}>
            <Search size={13} aria-hidden="true" className="shrink-0 text-text-secondary" />
            <label htmlFor="model-search" className="sr-only">
              Search models
            </label>
            <input id="model-search" type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search models and Hugging Face" className={cx("min-w-0 flex-1 border-0 bg-transparent text-stone-50 outline-none", wide ? "text-[13px]" : "text-base")} />
          </div>
            {wide ? (
              <FiltersButton filters={filters} onFilters={setFilters} makers={makers} onClear={clearFilters} />
            ) : (
              <button type="button" aria-haspopup="dialog" aria-label={`Filters, ${activePills(filters, "").length} on`} onClick={() => setSheet(true)} className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-[7px] border border-stone-700 bg-transparent px-2.5 text-xs text-stone-200">
                Filters{activePills(filters, "").length > 0 ? ` · ${activePills(filters, "").length}` : ""}
              </button>
            )}
            <Menu
              label={<ArrowUpDown size={13} aria-hidden="true" />}
              ariaLabel={`Sort: ${sortLabel}`}
              align="right"
              triggerClassName={cx("w-[30px] rounded-[7px] [border-width:1px] border-stone-700 bg-transparent !px-0 text-stone-200 hover:bg-stone-850", wide ? "min-h-7" : "min-h-9")}
              items={SORT_OPTIONS.map((o) => ({ id: o.id, label: o.label, checked: sortChoice(sort) === o.id, onSelect: () => setSort(sortFromChoice(o.id)) }))}
            />
          </div>
          {tabs}
          {fitBox}
          {pills.length > 0 || copiesName ? (
            <div aria-label="Active filters" className="flex flex-wrap items-center gap-1.5">
              {copiesName ? (
                <span className="inline-flex h-6 items-center gap-0.5 rounded-full border border-[#7a3d0a] bg-[#3a2716] pl-2 pr-0.5 text-xs text-[#ffd8b0]">
                  Copies of {copiesName}
                  <button type="button" aria-label={`Show all copies, not only those of ${copiesName}`} onClick={() => setCopiesFor(null)} className="inline-flex size-6 cursor-pointer items-center justify-center rounded-full border-0 bg-transparent text-[#ffd8b0]">
                    <X size={11} aria-hidden="true" />
                  </button>
                </span>
              ) : null}
              <Pills filters={filters} query={query} onFilters={setFilters} onQuery={setQuery} onClear={clearFilters} />
              <span role="status" className="ml-auto text-xs text-text-secondary">
                <strong className="font-semibold text-stone-50">{shownCount}</strong> of {inThisTab} models
              </span>
            </div>
          ) : null}
        </header>
        {extras}
        <div className="min-h-0 flex-1 overflow-y-auto overflow-x-hidden">
          {listBody}
          {/* Ways to find more models sit under the list, out of the way of the rows. */}
          {hostHere ? (
            <div className="flex flex-none flex-wrap items-start gap-y-1 border-t border-stone-850 pt-3 max-[899px]:pb-3">
              {tab !== "downloaded" ? <HfSearch query={query} onOpen={(id) => { setPicked(id); setDetailOpen(true); }} /> : null}
              <FoundModels part="chooser" />
              <Link to="/settings?tab=sources" className="inline-flex min-h-9 items-center gap-1.5 px-4 text-[13px] text-text-secondary no-underline hover:text-stone-50">
                <Link2 size={14} aria-hidden="true" />
                Add from a link
              </Link>
            </div>
          ) : null}
        </div>
      </div>
      {wide ? <SplitHandle value={split} onChange={setSplit} /> : null}
      <FilterSheet
        open={sheet}
        onClose={() => setSheet(false)}
        filters={filters}
        onFilters={setFilters}
        makers={makers}
        count={shownCount}
        sort={sortChoice(sort)}
        onSort={(v) => setSort(sortFromChoice(v))}
        onReset={() => {
          setFilters(DEFAULT_FILTERS);
          setSort(null);
        }}
      />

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
