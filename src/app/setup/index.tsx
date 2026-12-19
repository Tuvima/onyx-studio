import { useEffect, useMemo, useState } from "react";
import type { ReactNode } from "react";
import { useNavigate } from "react-router";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, FolderOpen, Package, Search } from "lucide-react";
import { adoptBasalt, adoptModels, getCatalog, getHardwareReport, getInstallStatus, getLocations, listDrives, listLocalModels, pauseDownload, pickFolder, recommend, scanExisting, setLocations, startDownload } from "../../lib/api";
import { idMatches } from "../../lib/catalogIds";
import { localModel } from "../../lib/api";
import { usePrefs } from "../chat/prefs";
import type { CatalogModel, Recommendation } from "../../lib/api";
import { Button, cx, formatBytes, formatSpeed, toShownError, useDownloads } from "../../components";
import { chipAbilities, ABILITY_LABELS } from "../models/modelRows";
import { childPath, finishSetup, folderChoices, parentPath, setupDoneBefore } from "./setupState";
import type { FolderChoice } from "./setupState";

const STEPS = ["Folder", "First model", "Download"] as const;

function Stepper({ step }: { step: number }) {
  return (
    <ol aria-label="Setup progress" className="absolute left-1/2 m-0 flex -translate-x-1/2 list-none items-center gap-2.5 p-0 text-[13px] max-[900px]:hidden">
      {STEPS.map((label, i) => (
        <li key={label} aria-current={i === step ? "step" : undefined} className={cx("flex items-center gap-2", i === step ? "font-semibold text-stone-50" : i < step ? "text-stone-200" : "text-text-secondary")}>
          {i > 0 ? <span aria-hidden="true" className="mr-1 h-px w-8 bg-stone-700" /> : null}
          <span aria-hidden="true" className={cx("size-2.5 rounded-full", i === step ? "bg-ember-500" : i < step ? "bg-stone-200" : "box-border border-2 border-stone-600")} />
          {label}
        </li>
      ))}
    </ol>
  );
}

function Frame({ step, onSkip, skipLabel = "Skip setup", footer, children, wide }: { step: number; onSkip: () => void; skipLabel?: string; footer: ReactNode; children: ReactNode; wide?: boolean }) {
  return (
    <div className="flex h-dvh flex-col bg-stone-950 text-stone-200">
      <header className="relative flex flex-none items-center gap-4 border-b border-stone-850 px-7 py-[18px] max-[640px]:px-4">
        <img src="/brand/onyx-studio-wordmark-on-dark.svg" alt="Onyx Studio" className="h-[22px] w-auto" />
        <Stepper step={step} />
        <button type="button" onClick={onSkip} className="ml-auto inline-flex min-h-9 cursor-pointer items-center rounded-lg border border-stone-700 bg-transparent px-3 text-[13px] text-stone-200 hover:bg-stone-900">
          {skipLabel}
        </button>
      </header>
      <main className="flex min-h-0 flex-1 justify-center overflow-y-auto px-6 py-12 max-[640px]:px-4 max-[640px]:py-6">
        <div className={cx("flex w-full flex-col gap-5", wide ? "max-w-[1040px]" : "max-w-[680px]")}>{children}</div>
      </main>
      <footer className="flex flex-none flex-wrap items-center gap-3 border-t border-stone-850 bg-stone-900 px-7 py-4 max-[640px]:px-4">{footer}</footer>
    </div>
  );
}

function Heading({ n, title, sub }: { n: number; title: string; sub: string }) {
  return (
    <div className="flex flex-col gap-2">
      <span className="text-[13px] text-text-secondary">Step {n} of 3</span>
      <h1 className="m-0 text-[28px] font-semibold leading-[1.15] text-stone-50 max-[640px]:text-2xl">{title}</h1>
      <p className="m-0 leading-normal text-text-secondary">{sub}</p>
    </div>
  );
}

/**
 * The simplified first-run setup: where to keep things, a first model, then the download in the background.
 * Skippable at every step; skipping (or finishing) is remembered and it is never shown by itself again.
 * Settings › This computer › Run setup again opens it on purpose.
 */
export function SetupRoute() {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const [step, setStep] = useState(0);
  const [folder, setFolder] = useState<FolderChoice | null>(null);
  const [custom, setCustom] = useState<string | null>(null);
  const [changing, setChanging] = useState(false);
  const [installEngine, setInstallEngine] = useState(true);
  const [usingFound, setUsingFound] = useState<{ dir: string } | null>(null);
  const [foundNote, setFoundNote] = useState<string | null>(null);
  const [adopting, setAdopting] = useState(false);
  const [modelId, setModelId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const drives = useQuery({ queryKey: ["drives"], queryFn: listDrives, staleTime: 60_000 });
  const found = useQuery({ queryKey: ["scan-existing"], queryFn: () => scanExisting(), staleTime: Infinity, retry: false });
  const choices = useMemo(() => folderChoices(drives.data ?? []), [drives.data]);
  // Run again: start from where things are kept now, with the engine that is already installed.
  const engine = useQuery({ queryKey: ["install-status"], queryFn: getInstallStatus });
  const locs = useQuery({ queryKey: ["locations"], queryFn: getLocations });
  const ranBefore = useQuery({ queryKey: ["setup-ran-before"], queryFn: setupDoneBefore, staleTime: Infinity });
  const engineInstalled = ranBefore.data === true && engine.data?.installed === true;
  const current: FolderChoice | null =
    engineInstalled && locs.data ? { path: parentPath(locs.data.models), drive: "Where Onyx keeps them now", freeBytes: 0, usedPercent: 0, recommended: false } : null;
  const chosen: FolderChoice | null = custom ? { path: custom, drive: "Your folder", freeBytes: 0, usedPercent: 0, recommended: false } : (folder ?? current ?? choices[0] ?? null);
  const keepingCurrent = !custom && !folder && current !== null;
  const [engineTouched, setEngineTouched] = useState(false);
  useEffect(() => {
    if (engineInstalled && !engineTouched) setInstallEngine(false);
  }, [engineInstalled, engineTouched]);

  // Every way out (Skip, Skip for now, Browse all models, Close, Open Onyx Studio) remembers an unticked
  // "Install the Basalt engine here", so the engine bar waits for the person instead of installing anyway.
  const leave = async (outcome: "done" | "skipped", to = "/models") => {
    await finishSetup(outcome, { engineLater: !installEngine && !usingFound && !engineInstalled });
    await qc.invalidateQueries({ queryKey: ["engine-later"] });
    await qc.invalidateQueries({ queryKey: ["launch-state"] });
    void navigate(to, { replace: true });
  };

  const foundBasalt = found.data?.basalt[0] ?? null;
  const foundFolders = found.data?.modelFolders ?? [];
  const foundCount = foundFolders.reduce((n, f) => n + f.models.length, 0);
  const foundBytes = foundFolders.reduce((n, f) => n + f.models.reduce((m, x) => m + x.size, 0), 0);
  const foundWhere = foundBasalt?.dir ?? foundFolders[0]?.folder ?? "";

  async function adoptFound() {
    setAdopting(true);
    setFoundNote(null);
    try {
      if (foundBasalt) {
        const o = await adoptBasalt(foundBasalt.dir);
        if (o.kind !== "adopted") {
          setFoundNote(o.kind === "not-usable" ? o.message : "Onyx found a Basalt there but can't use it as it is. You can install a fresh copy instead.");
          setInstallEngine(true);
        } else {
          setInstallEngine(false);
          void qc.invalidateQueries({ queryKey: ["install-status"] });
        }
      }
      for (const f of foundFolders) await adoptModels(f.folder, f.models.map((m) => m.id));
      void qc.invalidateQueries({ queryKey: ["local-models"] });
      setUsingFound({ dir: foundWhere });
    } catch (e) {
      setFoundNote(toShownError(e).message);
    } finally {
      setAdopting(false);
    }
  }

  const saveFolder = useMutation({
    mutationFn: async () => {
      if (!usingFound && chosen) {
        const loc = await getLocations();
        const keepEngine = !installEngine && (foundBasalt !== null || engineInstalled);
        await setLocations(keepEngine ? loc.basalt : childPath(chosen.path, "basalt"), keepingCurrent ? loc.models : childPath(chosen.path, "models"));
        void qc.invalidateQueries({ queryKey: ["locations"] });
      }
    },
    onSuccess: () => {
      setError(null);
      setStep(1);
    },
    onError: (e) => setError(toShownError(e).message),
  });

  const skip = () => void leave("skipped", "/models");

  if (step === 0) {
    return (
      <Frame
        step={0}
        onSkip={skip}
        footer={
          <>
            <Button variant="ghost" className="border border-stone-700" disabled>
              Back
            </Button>
            <span className="ml-auto text-[13px] text-text-secondary max-[640px]:hidden">Next: pick a first model</span>
            <Button variant="primary" className="min-h-11 px-[22px]" disabled={saveFolder.isPending || (!chosen && !usingFound) || engine.isPending || ranBefore.isPending} onClick={() => saveFolder.mutate()}>
              Next
            </Button>
          </>
        }
      >
        <Heading n={1} title="Where should Onyx keep things?" sub="Models are big, about 5 to 35 GB each, so Onyx suggests the drive with the most free space." />
        {!usingFound && (foundBasalt || foundCount > 0) ? (
          <div role="status" className="flex flex-wrap items-center gap-3.5 rounded-xl border border-stone-700 bg-stone-900 px-4 py-3.5">
            <Search size={20} aria-hidden="true" className="text-ember-400" />
            <div className="flex min-w-[260px] flex-1 flex-col gap-0.5">
              <strong className="font-semibold text-stone-50">Already have Basalt or models?</strong>
              <span className="text-[13px] text-stone-200">
                Onyx found them in <strong className="font-semibold text-stone-50">{foundWhere}</strong>: {foundBasalt ? "the Basalt engine" : ""}
                {foundBasalt && foundCount > 0 ? " and " : ""}
                {foundCount > 0 ? `${foundCount} ${foundCount === 1 ? "model" : "models"} (${formatBytes(foundBytes)})` : ""}.
              </span>
            </div>
            <Button variant="ghost" className="border border-ember-500" disabled={adopting} onClick={() => void adoptFound()}>
              {adopting ? "Checking…" : "Use them"}
            </Button>
          </div>
        ) : null}
        {usingFound ? (
          <div role="status" className="flex flex-wrap items-center gap-3 rounded-xl border border-ok bg-stone-900 px-4 py-3.5 text-stone-50">
            <Check size={20} aria-hidden="true" className="text-ok" />
            <span className="min-w-[260px] flex-1">
              Using what you have in <strong className="font-semibold">{usingFound.dir}</strong>. Nothing is copied or moved.
            </span>
            <Button variant="ghost" onClick={() => { setUsingFound(null); setInstallEngine(true); }}>
              Undo
            </Button>
          </div>
        ) : null}
        {foundNote ? <p role="alert" className="m-0 text-stone-50">{foundNote}</p> : null}

        <section aria-labelledby="folder-h" className="flex flex-col gap-3 rounded-[14px] border border-stone-850 bg-stone-900 p-[18px]">
          <h2 id="folder-h" className="m-0 text-sm font-semibold text-text-secondary">{usingFound ? "Models and engine" : "New models go in"}</h2>
          {usingFound ? (
            <p className="m-0 text-stone-50">{usingFound.dir}</p>
          ) : chosen ? (
            <div className="flex flex-wrap items-center gap-3.5">
              <FolderOpen size={36} aria-hidden="true" strokeWidth={1.6} className="text-stone-200" />
              <div className="flex min-w-[220px] flex-1 flex-col gap-1">
                <span className="flex flex-wrap items-center gap-2.5">
                  <strong className="break-all text-lg font-semibold text-stone-50">{chosen.path}</strong>
                  {chosen.recommended ? <span className="rounded-full bg-ember-500 px-2 py-0.5 text-xs font-semibold text-stone-950">Recommended</span> : null}
                </span>
                <span className="text-[13px] text-text-secondary">
                  {chosen.drive}
                  {chosen.freeBytes > 0 ? (
                    <>
                      {" · "}
                      <strong className="font-semibold text-stone-200">{formatBytes(chosen.freeBytes)} free</strong>
                    </>
                  ) : null}
                </span>
                {chosen.freeBytes > 0 ? (
                  <span role="img" aria-label={`Drive ${chosen.usedPercent}% full`} className="mt-1 block h-1.5 w-full max-w-80 overflow-hidden rounded-full bg-stone-800">
                    <span className="block h-full bg-stone-500" style={{ width: `${chosen.usedPercent}%` }} />
                  </span>
                ) : null}
              </div>
              <Button variant="secondary" aria-expanded={changing} onClick={() => setChanging(!changing)}>
                Change…
              </Button>
            </div>
          ) : (
            <p className="m-0 text-text-secondary" aria-busy="true">Looking at your drives…</p>
          )}
          {changing && !usingFound ? (
            <div role="radiogroup" aria-label="Drives" className="flex flex-col gap-0.5 rounded-[10px] border border-stone-800 bg-stone-950 p-1.5">
              {choices.map((d) => {
                const on = !custom && chosen?.path === d.path;
                return (
                  <button
                    key={d.path}
                    type="button"
                    role="radio"
                    aria-checked={on}
                    onClick={() => {
                      setFolder(d);
                      setCustom(null);
                      setChanging(false);
                    }}
                    className={cx("flex min-h-11 cursor-pointer items-center gap-3 rounded-lg border-0 px-3 text-left text-stone-50", on ? "bg-stone-850" : "bg-transparent hover:bg-stone-900")}
                  >
                    <span aria-hidden="true" className={cx("size-3.5 rounded-full", on ? "border-[4px] border-ember-500" : "border-2 border-stone-600")} />
                    <span className="flex-1 break-all">{d.path}</span>
                    <span className="text-[13px] text-text-secondary">{d.drive} · {formatBytes(d.freeBytes)} free</span>
                  </button>
                );
              })}
              <button
                type="button"
                onClick={() =>
                  void pickFolder("").then((p) => {
                    if (p) {
                      setCustom(p);
                      setChanging(false);
                    }
                  })
                }
                className="min-h-9 cursor-pointer self-start border-0 bg-transparent px-3 text-ember-400"
              >
                Choose another folder…
              </button>
            </div>
          ) : null}
          <label className="flex cursor-pointer items-start gap-3 border-t border-stone-850 pt-3">
            <input type="checkbox" checked={installEngine} onChange={(e) => { setEngineTouched(true); setInstallEngine(e.target.checked); }} className="mt-0.5 size-[18px] accent-ember-500" />
            <span className="flex flex-col gap-0.5">
              <span className="text-stone-50">Install the Basalt engine here (about 400 MB)</span>
              <span className="text-[13px] text-text-secondary">
                {usingFound && foundBasalt
                  ? "Not needed: Onyx will use the Basalt engine it found. Tick to install a fresh copy instead."
                  : engineInstalled && !installEngine
                    ? `Not needed: Basalt ${engine.data?.version ?? ""} is already installed. Tick to install a fresh copy here.`
                    : "Basalt is the engine that runs models on your graphics card. No admin rights needed."}
              </span>
            </span>
          </label>
        </section>
        {error ? <p role="alert" className="m-0 text-error">{error}</p> : null}
        <p className="m-0 text-[13px] text-text-secondary">You can move models or change this later in Settings › Engine and folders.</p>
      </Frame>
    );
  }

  return (
    <StepsTwoThree
      step={step}
      setStep={setStep}
      modelId={modelId}
      setModelId={setModelId}
      folderLabel={chosen?.path ?? ""}
      drive={chosen}
      skip={skip}
      leave={leave}
    />
  );
}

function pickThree(recs: Recommendation[], catalog: CatalogModel[]) {
  const seen = new Set<string>();
  const out: { rec: Recommendation; model: CatalogModel }[] = [];
  for (const r of recs) {
    const model = catalog.find((m) => m.id === r.modelId);
    if (!model || seen.has(model.id) || r.fit.badge === "wont-run") continue;
    seen.add(model.id);
    out.push({ rec: r, model });
    if (out.length === 3) break;
  }
  return out;
}

const FIT = { "fits-gpu": ["bg-ok", "Fits on your graphics card"], "ram-help": ["bg-ember-300", "Runs with RAM help"], "wont-run": ["bg-error", "Too big for this PC"] } as const;

function StepsTwoThree({ step, setStep, modelId, setModelId, folderLabel, drive, skip, leave }: { step: number; setStep: (n: number) => void; modelId: string | null; setModelId: (id: string) => void; folderLabel: string; drive: FolderChoice | null; skip: () => void; leave: (o: "done" | "skipped", to?: string) => Promise<void> }) {
  const catalog = useQuery({ queryKey: ["catalog"], queryFn: getCatalog });
  const recs = useQuery({ queryKey: ["recommend", []], queryFn: () => recommend([]), staleTime: 60_000 });
  const report = useQuery({ queryKey: ["hardware-report"], queryFn: () => getHardwareReport(), staleTime: 60_000 });
  const install = useQuery({ queryKey: ["install-status"], queryFn: getInstallStatus });
  const downloads = useDownloads();
  const [error, setError] = useState<string | null>(null);
  const picks = useMemo(() => pickThree(recs.data ?? [], catalog.data ?? []), [recs.data, catalog.data]);
  const local = useQuery({ queryKey: ["local-models"], queryFn: listLocalModels });
  // A pick that is already on this PC (Onyx found it in step 1, say) is used, not downloaded again.
  const onPc = (id: string) => (local.data ?? []).some((l) => idMatches(catalog.data ?? [], l.catalogId, id));
  const current = picks.find((p) => p.model.id === modelId) ?? picks[0] ?? null;
  const currentOnPc = current !== null && onPc(current.model.id);
  const setLastModel = usePrefs((s) => s.setLastModel);
  const chatWithCurrent = () => {
    const file = current ? (local.data ?? []).find((l) => idMatches(catalog.data ?? [], l.catalogId, current.model.id)) : undefined;
    if (file) setLastModel(localModel(file.catalogId ?? file.id));
    void leave("done", "/chat");
  };
  const start = useMutation({
    mutationFn: () => startDownload(current!.model.id, current!.rec.pack.file),
    onSuccess: () => {
      setError(null);
      setStep(2);
    },
    onError: (e) => setError(toShownError(e).message),
  });
  const pause = useMutation({ mutationFn: (id: string) => pauseDownload(id) });
  const dl = current ? downloads.find((d) => d.modelId === current.model.id && d.state !== "cancelled") : undefined;
  useEffect(() => {
    document.title = "Set up · Onyx Studio";
  }, []);

  if (step === 1) {
    const gpu = report.data?.gpus[0];
    return (
      <Frame
        step={1}
        wide
        onSkip={skip}
        footer={
          <>
            <Button variant="ghost" className="border border-stone-700" onClick={() => setStep(0)}>
              Back
            </Button>
            <button type="button" className="ml-auto min-h-11 cursor-pointer border-0 bg-transparent px-3 text-sm text-stone-200 hover:text-stone-50" onClick={() => void leave("done", "/models")}>
              Skip for now
            </button>
            {local.isPending ? (
              // Until we know what is already on this PC, don't offer a download that may not be needed.
              <Button variant="secondary" className="min-h-11 px-[22px]" disabled aria-busy="true">
                Checking…
              </Button>
            ) : currentOnPc && current ? (
              <Button variant="primary" className="min-h-11 px-[22px]" onClick={chatWithCurrent}>
                Start chatting with {current.model.name}
              </Button>
            ) : (
              <Button variant="primary" className="min-h-11 px-[22px]" disabled={!current || start.isPending} onClick={() => start.mutate()}>
                {current ? `Download ${current.model.name} (${formatBytes(current.rec.pack.totalSize)})` : "Download"}
              </Button>
            )}
          </>
        }
      >
        <div className="flex flex-wrap items-end gap-4">
          <div className="min-w-[320px] flex-1">
            <Heading n={2} title="Pick your first model" sub="Three good picks for this PC. You can add more any time." />
          </div>
          <div aria-label="This PC" className="flex flex-wrap gap-2">
            {gpu ? <Chip>{gpu.name.replace(/^NVIDIA\s+(GeForce\s+)?/i, "")} <b>{Math.round(gpu.vramMib / 1024)} GB</b></Chip> : null}
            {report.data && report.data.ram.totalBytes > 0 ? <Chip>RAM <b>{Math.round(report.data.ram.totalBytes / 1024 ** 3)} GB</b></Chip> : null}
            {drive && drive.freeBytes > 0 ? <Chip>{drive.path.slice(0, 2)} <b>{formatBytes(drive.freeBytes)} free</b></Chip> : null}
          </div>
        </div>
        {recs.isLoading || catalog.isLoading ? <p className="m-0 text-text-secondary" aria-busy="true">Finding good models for this PC…</p> : null}
        <div role="radiogroup" aria-label="First model" className="grid grid-cols-3 gap-3.5 max-[900px]:grid-cols-1">
          {picks.map((p, i) => {
            const on = p.model.id === current?.model.id;
            const [dot, words] = FIT[p.rec.fit.badge];
            return (
              <button
                key={p.model.id}
                type="button"
                role="radio"
                aria-checked={on}
                onClick={() => setModelId(p.model.id)}
                className={cx("flex cursor-pointer flex-col gap-3 rounded-[14px] border-2 p-[18px] text-left text-inherit", on ? "border-ember-500 bg-[#232630]" : "border-stone-850 bg-stone-900 hover:bg-[#20232a]")}
              >
                <span className="flex w-full items-center gap-2.5">
                  <span aria-hidden="true" className="flex size-9 shrink-0 items-center justify-center rounded-[10px] bg-stone-800 font-bold text-ember-400">{(p.model.maker || p.model.name)[0]}</span>
                  <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                    <strong className="truncate text-base font-semibold text-stone-50">{p.model.name}</strong>
                    <span className="truncate text-xs text-text-secondary">{p.model.maker}</span>
                  </span>
                  <span aria-hidden="true" className={cx("size-[18px] shrink-0 rounded-full", on ? "border-[5px] border-ember-500" : "border-2 border-stone-600")} />
                </span>
                {i === 0 ? <span className="self-start rounded-full bg-ember-500 px-2 py-0.5 text-xs font-semibold text-stone-950">Recommended</span> : null}
                <span className="text-sm leading-[1.45] text-stone-200">{p.model.description || p.rec.reason}</span>
                <span className="flex items-center gap-2 text-[13px]">
                  <span aria-hidden="true" className={cx("size-[9px] rounded-full", dot)} />
                  <span className="text-stone-50">{words}</span>
                  <span className={cx("ml-auto", onPc(p.model.id) ? "text-ok" : "text-text-secondary")}>{onPc(p.model.id) ? "On this PC" : formatBytes(p.rec.pack.totalSize)}</span>
                </span>
                <span className="flex flex-wrap gap-1.5">
                  {chipAbilities(p.model.abilities).map((a) => (
                    <span key={a} className="rounded-md bg-stone-850 px-2 py-0.5 text-xs text-stone-200">{ABILITY_LABELS[a]}</span>
                  ))}
                </span>
              </button>
            );
          })}
        </div>
        {error ? <p role="alert" className="m-0 text-error">{error}</p> : null}
        <div className="flex flex-wrap items-center gap-[18px] text-[13px] text-text-secondary">
          <span><span className="text-ok">●</span> Fits on your graphics card: fastest</span>
          <span><span className="text-ember-300">●</span> Runs with RAM help: a bit slower</span>
          <button type="button" onClick={() => void leave("done", "/models")} className="ml-auto min-h-11 cursor-pointer border-0 bg-transparent text-sm text-ember-400 underline underline-offset-2">
            Browse all models
          </button>
        </div>
      </Frame>
    );
  }

  const pct = dl && dl.totalSize > 0 ? Math.min(100, Math.floor((dl.doneBytes / dl.totalSize) * 100)) : 0;
  const mins = dl?.etaSecs != null ? Math.max(1, Math.round(dl.etaSecs / 60)) : null;
  return (
    <Frame
      step={2}
      onSkip={() => void leave("done", "/models")}
      skipLabel="Close setup"
      footer={
        <>
          <Button variant="ghost" className="border border-stone-700" onClick={() => setStep(1)}>
            Back
          </Button>
          <span className="ml-auto text-[13px] text-text-secondary max-[640px]:hidden">The download continues in the background</span>
          <Button variant="primary" className="min-h-11 px-[22px]" onClick={() => void leave("done", "/models")}>
            Open Onyx Studio
          </Button>
        </>
      }
    >
      <Heading n={3} title="Downloading. You can start using Onyx now." sub="The download keeps going in the background, even if you close this window." />
      {current ? (
        <section aria-label="Download progress" className="flex flex-col gap-4 rounded-[14px] border border-stone-850 bg-stone-900 p-5">
          <div className="flex items-center gap-3">
            <span aria-hidden="true" className="flex size-10 items-center justify-center rounded-[10px] bg-stone-800 font-bold text-ember-400">{(current.model.maker || current.model.name)[0]}</span>
            <div className="flex min-w-0 flex-1 flex-col gap-0.5">
              <strong className="text-base font-semibold text-stone-50">{current.model.name}</strong>
              <span className="truncate text-[13px] text-text-secondary">{current.rec.pack.quant} · {formatBytes(current.rec.pack.totalSize)}{folderLabel ? ` · to ${childPath(folderLabel, "models")}` : ""}</span>
            </div>
            {dl && dl.state === "downloading" ? (
              <Button variant="ghost" className="border border-stone-700" disabled={pause.isPending} onClick={() => pause.mutate(dl.id)}>
                Pause
              </Button>
            ) : null}
          </div>
          <div role="progressbar" aria-label={`${current.model.name} download`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} className="h-2.5 overflow-hidden rounded-full bg-stone-850">
            <span className="block h-full bg-ember-500" style={{ width: `${pct}%` }} />
          </div>
          <div className="flex flex-wrap justify-between gap-3 text-sm">
            <span className="text-stone-50">
              {dl ? `${formatBytes(dl.doneBytes)} of ${formatBytes(dl.totalSize)} · ${pct}%` : "Starting…"}
              {dl?.state === "paused" ? " · Paused" : dl?.state === "done" ? " · Done" : ""}
            </span>
            {dl && dl.state === "downloading" ? (
              <span>
                <span className="font-semibold text-ember-300">{formatSpeed(dl.speedBps)}</span>
                {mins ? <span className="text-text-secondary"> · about {mins} {mins === 1 ? "minute" : "minutes"} left</span> : null}
              </span>
            ) : null}
          </div>
          <ul className="m-0 flex list-none flex-col gap-2 border-t border-stone-850 p-0 pt-3 text-[13px]">
            <Item done={!!install.data?.installed}>{install.data?.installed ? "Basalt engine installed" : "Basalt engine is being installed (see the bar in the app)"}</Item>
            <Item done>Download checked against Hugging Face as it arrives</Item>
            <Item done={dl?.state === "done"}>Settings for this PC are picked automatically when it finishes</Item>
          </ul>
        </section>
      ) : (
        <p className="m-0 text-text-secondary">No model was picked. You can download one any time from Models.</p>
      )}
      <div className="flex items-start gap-3 rounded-xl border border-dashed border-stone-700 bg-stone-950 px-4 py-3.5 text-stone-200">
        <Package size={18} aria-hidden="true" className="mt-0.5 shrink-0 text-text-secondary" />
        <span className="leading-normal">
          When it&apos;s done it will be ready in <strong className="font-semibold text-stone-50">Models</strong>, and Onyx will let you know with a Start chat button. Progress also shows at the bottom of the sidebar.
        </span>
      </div>
    </Frame>
  );
}

function Chip({ children }: { children: ReactNode }) {
  return <span className="rounded-full border border-stone-850 bg-stone-900 px-2.5 py-1 text-xs [&_b]:font-semibold [&_b]:text-stone-50">{children}</span>;
}

function Item({ done, children }: { done?: boolean; children: ReactNode }) {
  return (
    <li className="flex items-center gap-2.5">
      {done ? <Check size={16} aria-hidden="true" className="text-ok" /> : <span aria-hidden="true" className="flex w-4 justify-center"><span className="size-2 rounded-full bg-ember-500" /></span>}
      <span className={done ? "text-stone-200" : "text-stone-50"}>{children}</span>
    </li>
  );
}
