import { useEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ArrowLeft, ChevronDown, ExternalLink, MoreHorizontal, Pause } from "lucide-react";
import { getHfDetails, getPackFits, isMobile } from "../../lib/api";
import type { DownloadItem, FitBadge, ModelUpdate, PackFit } from "../../lib/api";
import { Button, Menu, Progress, SafeMarkdown, cx, downloadDetails, formatBytes, useLinkPrompt } from "../../components";
import { ABILITY_LABELS, SOURCE_LABELS, chipAbilities } from "./modelRows";
import type { ModelRow } from "./modelRows";
import { Monogram, agoText } from "./ModelsList";
import { COMMUNITY_LABEL } from "./HfSearch";

const HF = "https://huggingface.co";

/** One plain sentence per fit, with a dot (colour plus words, never colour alone). */
export const FIT_LINE: Record<FitBadge, { colour: string; words: string }> = {
  "fits-gpu": { colour: "bg-ok", words: "Fits on your graphics card" },
  "ram-help": { colour: "bg-ember-300", words: "Uses your graphics card and RAM" },
  "wont-run": { colour: "bg-error", words: "Too big for this PC" },
};

/** "48,213" for counts: the full number, nothing hidden. */
function count(n: number | null | undefined): string {
  return n == null ? "–" : n.toLocaleString("en-US");
}

/** "35.1B parameters". */
export function parameterText(n: number | null | undefined): string | null {
  if (!n) return null;
  return n >= 1e9 ? `${(n / 1e9).toFixed(n >= 1e11 ? 0 : 1).replace(/\.0$/, "")}B parameters` : `${Math.round(n / 1e6)}M parameters`;
}

/** "35B" from a name such as "Qwen4 (35B)" or an id such as "Qwen4-35B-A3B". */
export function parametersOf(row: ModelRow): string | null {
  const m = /(\d+(?:\.\d+)?)\s*B\b/i.exec(`${row.name} ${row.id}`);
  return m ? `${m[1]}B parameters` : null;
}

/** The version box's drop-down: the recommended file first and preselected, each with its size. */
export function VersionPicker({ packs, fits, value, onChange }: { packs: { file: string; quant: string; totalSize: number }[]; fits: PackFit[] | undefined; value: string; onChange: (file: string) => void }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (root.current && !root.current.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  const cur = packs.find((p) => p.file === value) ?? packs[0];
  const rec = (file: string) => fits?.find((x) => x.file === file)?.recommended === true;
  const line = (p: { quant: string; totalSize: number; file: string }) => (
    <>
      <span className="rounded-[5px] border border-stone-700 px-1.5 text-[11px] text-text-secondary">{p.quant}</span>
      <span className="min-w-0 flex-1 truncate">{formatBytes(p.totalSize)}</span>
      {rec(p.file) ? <span className="rounded-[5px] bg-stone-800 px-[7px] text-[11px] text-stone-200">Recommended</span> : null}
    </>
  );
  if (!cur) return null;
  return (
    <div ref={root} className="relative">
      <button
        type="button"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={`Version: ${cur.quant}, ${formatBytes(cur.totalSize)}${rec(cur.file) ? ", recommended" : ""}`}
        disabled={packs.length < 2}
        onClick={() => setOpen(!open)}
        className="flex min-h-10 w-full cursor-pointer items-center gap-2.5 rounded-[9px] border border-stone-700 bg-stone-950 px-3 text-left text-xs text-stone-50 disabled:cursor-default"
      >
        {line(cur)}
        {packs.length > 1 ? <ChevronDown size={14} aria-hidden="true" className="shrink-0 text-text-secondary" /> : null}
      </button>
      {open ? (
        <ul role="listbox" aria-label="Version" className="absolute left-0 right-0 top-full z-20 m-0 mt-1 flex list-none flex-col gap-0.5 rounded-xl border border-stone-700 bg-stone-900 p-1.5 shadow-[0_16px_40px_rgba(0,0,0,0.45)]">
          {packs.map((p) => (
            <li
              key={p.file}
              role="option"
              aria-selected={p.file === cur.file}
              tabIndex={0}
              onClick={() => {
                onChange(p.file);
                setOpen(false);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  onChange(p.file);
                  setOpen(false);
                }
              }}
              className={cx("flex min-h-9 cursor-pointer items-center gap-2.5 rounded-md px-2.5 text-xs text-stone-50 hover:bg-stone-850", p.file === cur.file && "bg-stone-850")}
            >
              {line(p)}
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}

export interface DetailProps {
  row: ModelRow;
  /** Where downloads go (shown on a host). */
  folder?: string;
  /** The pack (file name) chosen in the version select. */
  packFile: string | null;
  onPack: (file: string) => void;
  busy: boolean;
  onDownload: () => void;
  onPause: () => void;
  onCancel: () => void;
  onStartChat: () => void;
  onDelete: () => void;
  onOpenFolder: () => void;
  /** Present below 900 px, where the detail is its own view. */
  onBack?: () => void;
  /** P37: the download of this model's newer version, when one is running. */
  updateDownload?: DownloadItem | null;
  onUpdate?: () => void;
  /** 0.8.3: community versions of this model (changed or repackaged by other people). */
  versions?: ModelRow[];
  /** Takes the person to this model in the list with its versions open. */
  onShowVersions?: () => void;
}

/**
 * A dense model uses all of itself for every word, so Basalt keeps it all on the graphics card: RAM can't help it
 * the way it helps a mixture-of-experts model such as Qwen4. Shown for the list's own models, whose kind is known.
 */
export function denseNote(r: ModelRow): string | null {
  const known = r.source === "onyx-pick" || r.source === "basalt-official";
  if (!known || r.catalog?.kind !== "dense") return null;
  return "This model has to fit on your graphics card. Your computer's RAM can't help it run, as it can for models like Qwen4, because it uses all of itself for every word.";
}

/** P37: "A new version of this model is out · Update", and what the update is doing. */
export function UpdateNotice({ name, update, download, busy, onUpdate }: { name: string; update: ModelUpdate; download: DownloadItem | null | undefined; busy: boolean; onUpdate?: () => void }) {
  const downloading = update.status === "downloading" && download && download.state !== "done";
  const percent = download && download.totalSize > 0 ? Math.min(100, Math.floor((download.doneBytes / download.totalSize) * 100)) : null;
  return (
    <section aria-label="A new version is out" className="flex flex-col gap-2 rounded-xl border border-ember-500 bg-stone-900 p-4">
      <h3 className="m-0 text-base font-semibold text-stone-50">A new version of this model is out</h3>
      <p className="m-0 text-[13px] text-text-secondary">
        The version on Hugging Face has changed since you downloaded {name}. Updating downloads the new one beside your current copy. Your current copy keeps working, and it is only replaced once the new one is checked and has started once.
      </p>
      {downloading ? (
        <div className="flex flex-col gap-1.5">
          <Progress value={percent} label={`Downloading the new version of ${name}`} />
          <span className="text-[13px] text-stone-200">{downloadDetails(download)}</span>
        </div>
      ) : update.status === "testing" ? (
        <span role="status" className="text-[13px] text-stone-200">The new version is downloaded and checked. Making sure it starts…</span>
      ) : update.status === "downloading" ? (
        <span role="status" className="text-[13px] text-stone-200">Finishing the update…</span>
      ) : (
        <>
          {update.message ? <span role="status" className={cx("text-[13px]", update.status === "failed" ? "text-error" : "text-text-secondary")}>{update.message}</span> : null}
          <div>
            <Button variant="primary" disabled={busy || !onUpdate} aria-label={`Update ${name}`} onClick={onUpdate}>
              {update.status === "failed" ? "Try the update again" : `Update · ${formatBytes(update.newPack.totalSize)}`}
            </Button>
          </div>
        </>
      )}
    </section>
  );
}


/** The right-hand pane: the model, one Version box with the action, its details, then the model card as written. */
export function ModelDetail({ row: r, folder, packFile, onPack, busy, onDownload, onPause, onCancel, onStartChat, onDelete, onOpenFolder, onBack, updateDownload, onUpdate, versions = [], onShowVersions }: DetailProps) {
  const [why, setWhy] = useState(false);
  const { openLink, dialog: linkDialog } = useLinkPrompt();
  const repo = r.catalog?.repo ?? "";
  // Neither query holds up the page: the version list and the facts fill in when they arrive.
  const packFits = useQuery({ queryKey: ["pack-fits", r.id], queryFn: () => getPackFits(r.id), enabled: !!r.catalog, staleTime: 60_000 });
  const hf = useQuery({ queryKey: ["hf-details", repo], queryFn: () => getHfDetails(repo), enabled: repo !== "", staleTime: 60 * 60_000, retry: false });
  const info = hf.data?.info ?? null;
  const packs = r.catalog?.packs ?? [];
  const pack = packs.find((p) => p.file === packFile) ?? packs[0];
  const packFit = packFits.data?.find((f) => f.file === pack?.file)?.fit;
  const fit = packFit ?? (r.fit ? { badge: r.fit, why: r.fitWhy } : null);
  const params = parameterText(info?.parameters)?.replace(" parameters", "") ?? parametersOf(r)?.replace(" parameters", "") ?? null;
  const chips = chipAbilities(r.abilities, info?.abilities);
  const downloading = r.state === "downloading" || r.state === "paused";
  const dl = r.download;
  const downloads = info?.downloads ?? r.downloads;
  const updatedAt = info?.lastModified ?? r.updated;
  // A community file with no published checksum can't be verified, so it isn't offered.
  const noChecksum = r.source === "community" && !!pack && pack.parts.some((f) => !f.sha256);
  const installed = r.local ? packs.find((p) => p.file === r.local?.file) : undefined;

  return (
    <article aria-label={r.name} className="flex min-w-0 flex-col gap-[18px] p-5 md:px-7 md:py-[22px]">
      {linkDialog}
      {onBack ? (
        <div className="min-[900px]:hidden">
          <Button variant="ghost" size="sm" onClick={onBack} leading={<ArrowLeft size={14} aria-hidden="true" />}>
            Back
          </Button>
        </div>
      ) : null}

      <header className="flex flex-wrap items-center gap-4">
        <Monogram name={r.maker || r.name} big best={r.best} />
        <div className="flex min-w-0 flex-1 basis-48 flex-col gap-[3px]">
          <h2 className="m-0 text-[22px] font-bold leading-tight text-stone-50">{r.name}</h2>
          <span className="break-all text-xs text-text-secondary">{[r.maker, repo].filter(Boolean).join(" · ")}</span>
        </div>
        {repo ? (
          <Button variant="ghost" size="sm" onClick={() => openLink(`${HF}/${repo}`)} leading={<ExternalLink size={14} aria-hidden="true" />}>
            Open on Hugging Face
          </Button>
        ) : null}
      </header>

      <ul aria-label="Facts" className="m-0 flex list-none flex-wrap gap-2 p-0 text-xs text-stone-200">
        {downloads != null ? <li className="rounded-lg border border-stone-700 px-2.5 py-1">{count(downloads)} downloads</li> : null}
        {info?.likes != null ? <li className="rounded-lg border border-stone-700 px-2.5 py-1">{count(info.likes)} likes</li> : null}
        <li className={cx("rounded-lg border border-stone-700 px-2.5 py-1", r.source !== "community" && "text-ember-300")}>{SOURCE_LABELS[r.source]}</li>
        {updatedAt && agoText(updatedAt) !== "–" ? <li className="px-1 py-1 text-text-secondary">Updated {agoText(updatedAt)}</li> : null}
      </ul>

      {r.update ? <UpdateNotice name={r.name} update={r.update} download={updateDownload} busy={busy} onUpdate={onUpdate} /> : null}

      <section aria-label="Download" className="flex flex-col gap-3 rounded-xl border border-stone-700 bg-stone-900 p-3.5">
        <div className="flex items-center gap-2">
          <h3 className="m-0 text-sm font-semibold text-stone-50">Version</h3>
          <span className="flex-1" />
          {folder && !isMobile() ? <span className="min-w-0 truncate text-xs text-text-secondary">to {folder}</span> : null}
        </div>

        {r.catalog && packs.length > 0 && !r.local && !downloading ? (
          <VersionPicker packs={packs} fits={packFits.data} value={pack?.file ?? ""} onChange={onPack} />
        ) : r.local ? (
          <div className="flex min-h-10 items-center gap-2.5 rounded-[9px] border border-stone-700 bg-stone-950 px-3 text-xs text-stone-50">
            {installed ? <span className="rounded-[5px] border border-stone-700 px-1.5 text-[11px] text-text-secondary">{installed.quant}</span> : null}
            <span className="min-w-0 flex-1 truncate">{r.name} · {formatBytes(r.local.size)}</span>
          </div>
        ) : pack ? (
          <div className="flex min-h-10 items-center gap-2.5 rounded-[9px] border border-stone-700 bg-stone-950 px-3 text-xs text-stone-50">
            <span className="rounded-[5px] border border-stone-700 px-1.5 text-[11px] text-text-secondary">{pack.quant}</span>
            <span>{formatBytes(pack.totalSize)}</span>
          </div>
        ) : null}

        {r.source === "community" ? (
          <div aria-label="Community upload" role="group" className="flex flex-col gap-1 text-xs text-text-secondary">
            <span className="font-semibold text-stone-50">{COMMUNITY_LABEL}</span>
            <span>Uploaded by {r.maker}. Onyx Studio can&apos;t tell you what this model does or whether its maker can be trusted.</span>
            {pack ? (
              noChecksum ? (
                <span role="status" className="text-error">Hugging Face doesn&apos;t list a checksum for this file, so Onyx Studio can&apos;t check it and won&apos;t download it.</span>
              ) : (
                <span>Downloads are still checked: Onyx Studio verifies each file&apos;s size and the SHA-256 checksum Hugging Face lists for it.</span>
              )
            ) : null}
          </div>
        ) : null}

        {fit ? (
          <div className="flex flex-col gap-1.5">
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <span className="inline-flex items-center gap-1.5 rounded-md bg-stone-850 px-[9px] py-[3px] text-xs text-stone-50">
                <span aria-hidden="true" className={cx("size-[7px] rounded-full", FIT_LINE[fit.badge].colour)} />
                {FIT_LINE[fit.badge].words}
              </span>
              {fit.why ? (
                <button type="button" aria-expanded={why} onClick={() => setWhy(!why)} className="cursor-pointer border-0 bg-transparent p-0 text-xs text-text-secondary hover:text-stone-50">
                  {why ? "Hide details" : "Show details"}
                </button>
              ) : null}
            </div>
            {why && fit.why ? <p className="m-0 text-xs text-text-secondary">{fit.why}</p> : null}
            {denseNote(r) ? <p className="m-0 text-xs text-text-secondary">{denseNote(r)}</p> : null}
          </div>
        ) : (
          <span className="text-xs text-text-secondary">Checking how it runs on this PC…</span>
        )}

        {downloading && dl ? (
          <div className="flex flex-col gap-2">
            <Progress value={r.percent} label={`Downloading ${r.name}`} />
            <span className="text-[13px] text-stone-200">{downloadDetails(dl)}</span>
            <span className="text-xs text-text-secondary">Keeps going in the background, even if you close this window.</span>
            <div className="flex flex-wrap gap-2.5">
              {r.state === "downloading" ? (
                <Button variant="ghost" aria-label={`Pause downloading ${r.name}`} onClick={onPause} leading={<Pause size={14} aria-hidden="true" />}>
                  Pause
                </Button>
              ) : (
                <Button variant="primary" disabled={busy} aria-label={`Resume downloading ${r.name}`} onClick={onDownload}>
                  Resume
                </Button>
              )}
              <Button variant="ghost" aria-label={`Cancel downloading ${r.name}`} onClick={onCancel}>
                Cancel
              </Button>
            </div>
          </div>
        ) : r.state === "failed" ? (
          <div className="flex flex-col gap-2">
            <span className="text-[13px] text-error">{r.error ?? "The download stopped."}</span>
            <div>
              <Button variant="primary" disabled={busy} aria-label={`Try downloading ${r.name} again`} onClick={onDownload}>
                Try again
              </Button>
            </div>
          </div>
        ) : r.local ? (
          <div className="flex flex-wrap items-center gap-2.5">
            <span className="text-xs text-text-secondary">{isMobile() ? "On host" : "On this PC already"}</span>
            <span className="flex-1" />
            {/* Folders and deleting belong to the PC that holds the models, not to a phone. */}
            {isMobile() ? null : (
              <Menu
                label={<MoreHorizontal size={18} aria-hidden="true" />}
                ariaLabel={`More for ${r.name}`}
                align="right"
                triggerClassName="inline-flex h-9 w-9 items-center justify-center !px-0 rounded-lg [border-width:1px] border-stone-700 bg-transparent text-stone-200 hover:bg-stone-850"
                items={[
                  { id: "folder", label: "Open folder", onSelect: onOpenFolder },
                  { id: "delete", label: "Delete", danger: true, onSelect: onDelete },
                ]}
              />
            )}
            <Button variant="primary" disabled={busy} aria-label={`Start chat with ${r.name}`} onClick={onStartChat}>
              {r.state === "loaded" ? "Open chat" : "Start a chat"}
            </Button>
          </div>
        ) : (
          <div className="flex justify-end">
            <Button variant="primary" disabled={busy || !pack || noChecksum} aria-label={`Download ${r.name}`} onClick={onDownload}>
              {pack ? `Download ${formatBytes(pack.totalSize)}` : "Download"}
            </Button>
          </div>
        )}
      </section>

      <section aria-label="Details" className="flex flex-col gap-2.5">
        <h3 className="m-0 text-sm font-semibold text-stone-50">Details</h3>
        {r.catalog?.description ? <p className="m-0 leading-relaxed text-stone-200">{r.catalog.description}</p> : null}
        <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-3 gap-y-2 text-xs min-[640px]:grid-cols-[auto_1fr_auto_1fr]">
          {params ? (
            <>
              <dt className="text-text-secondary">Parameters</dt>
              <dd className="m-0 text-stone-200">{params}</dd>
            </>
          ) : null}
          <dt className="text-text-secondary">Licence</dt>
          <dd className="m-0 text-stone-200">{info?.license ?? "–"}</dd>
          {r.catalog ? (
            <>
              <dt className="text-text-secondary">Longest chat</dt>
              <dd className="m-0 text-stone-200">{r.catalog.maxContext.toLocaleString("en-US")} tokens</dd>
            </>
          ) : null}
          {chips.length > 0 ? (
            <>
              <dt className="text-text-secondary">Can do</dt>
              <dd className="m-0 text-stone-200">{chips.map((a) => ABILITY_LABELS[a]).join(", ")}</dd>
            </>
          ) : null}
        </dl>
        {versions.length > 0 && onShowVersions ? (
          <button type="button" onClick={onShowVersions} className="cursor-pointer self-start border-0 bg-transparent p-0 text-xs text-ember-400 hover:text-ember-300">
            {versions.length} community {versions.length === 1 ? "version" : "versions"} of this model ›
          </button>
        ) : null}
      </section>

      {repo ? (
        <section aria-label="Model card section" className="flex flex-col gap-2.5">
          <h3 className="m-0 text-sm font-semibold text-stone-50">Model card</h3>
          {hf.isLoading ? <span className="text-[13px] text-text-secondary">Loading the latest from Hugging Face…</span> : null}
          {hf.isError ? <span className="text-[13px] text-text-secondary">Hugging Face details aren&apos;t available right now (are you offline?). The summary above comes from the model list.</span> : null}
          {hf.data?.stale ? <span className="text-[13px] text-text-secondary">Showing details saved earlier, because Hugging Face can&apos;t be reached.</span> : null}
          {hf.data?.card ? (
            <div aria-label="Model card" className="overflow-x-auto rounded-xl border border-stone-850 p-4 text-[13px]">
              <SafeMarkdown text={hf.data.card} base={`${HF}/${repo}/resolve/main/`} onLink={openLink} />
            </div>
          ) : hf.data && !hf.isError ? (
            <span className="text-[13px] text-text-secondary">This model doesn&apos;t have a model card on Hugging Face.</span>
          ) : null}
        </section>
      ) : null}
    </article>
  );
}
