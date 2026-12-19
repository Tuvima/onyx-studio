import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ArrowLeft, Check, ChevronDown, Cpu, ExternalLink, HardDrive, MemoryStick, MoreHorizontal, Pause } from "lucide-react";
import { getHfDetails, getPackFits, isMobile } from "../../lib/api";
import type { DownloadItem, DriveInfo, FitBadge, HardwareReport, ModelUpdate, PackFit } from "../../lib/api";
import { Badge, Button, Menu, Progress, SafeMarkdown, cx, downloadDetails, formatBytes, useLinkPrompt } from "../../components";
import { AbilityChip } from "./AbilityChip";
import { FIT_LABELS, SOURCE_LABELS, chipAbilities } from "./modelRows";
import type { ModelRow } from "./modelRows";
import { COMMUNITY_LABEL } from "./HfSearch";

const HF = "https://huggingface.co";

/** Fit dots for the version list: colour plus a sentence, never colour alone. */
const DOT: Record<FitBadge, { colour: string; words: string }> = {
  "fits-gpu": { colour: "bg-ok", words: "Fits on your graphics card" },
  "ram-help": { colour: "bg-ember-300", words: "Runs with RAM help (slower)" },
  "wont-run": { colour: "bg-error", words: "Too big for this PC" },
};

/** "48,213" for counts, "48.2K" would hide detail, so keep the full number. */
function count(n: number | null | undefined): string {
  return n == null ? "–" : n.toLocaleString("en-US");
}

/** "35.1B parameters". */
export function parameterText(n: number | null | undefined): string | null {
  if (!n) return null;
  return n >= 1e9 ? `${(n / 1e9).toFixed(n >= 1e11 ? 0 : 1).replace(/\.0$/, "")}B parameters` : `${Math.round(n / 1e6)}M parameters`;
}

/** The version list: one row per pack with its fit dot, size and a Recommended tag, and a key underneath. */
export function VersionPicker({ packs, fits, value, onChange }: { packs: { file: string; quant: string; totalSize: number }[]; fits: PackFit[] | undefined; value: string; onChange: (file: string) => void }) {
  return (
    <div className="flex flex-col gap-2">
      <div role="radiogroup" aria-label="Version" className="flex flex-col gap-1.5">
        {packs.map((p) => {
          const f = fits?.find((x) => x.file === p.file);
          const dot = f ? DOT[f.fit.badge] : null;
          const on = p.file === value;
          return (
            <button
              key={p.file}
              type="button"
              role="radio"
              aria-checked={on}
              aria-label={`${p.quant}, ${formatBytes(p.totalSize)}${dot ? `, ${dot.words}` : ""}${f?.recommended ? ", recommended" : ""}`}
              onClick={() => onChange(p.file)}
              className={cx("flex min-h-11 w-full cursor-pointer items-center gap-3 rounded-lg border px-3 text-left text-stone-50", on ? "border-ember-500 bg-stone-850" : "border-stone-700 bg-transparent hover:bg-stone-850")}
            >
              <span aria-hidden="true" data-testid={`dot-${p.quant}`} data-fit={f?.fit.badge ?? "checking"} className={cx("size-3 shrink-0 rounded-full", dot ? dot.colour : "animate-pulse bg-stone-600")} />
              <span className="font-semibold">{p.quant}</span>
              <span className="text-[13px] text-text-secondary">{formatBytes(p.totalSize)}</span>
              {f?.recommended ? <Badge tone="ember" className="ml-auto">Recommended</Badge> : null}
            </button>
          );
        })}
      </div>
      <ul aria-label="Key" className="m-0 flex list-none flex-wrap gap-x-4 gap-y-1 p-0 text-xs text-text-secondary">
        {(Object.keys(DOT) as FitBadge[]).map((k) => (
          <li key={k} className="inline-flex items-center gap-1.5">
            <span aria-hidden="true" className={cx("inline-block size-2.5 rounded-full", DOT[k].colour)} />
            {DOT[k].words}
          </li>
        ))}
      </ul>
    </div>
  );
}

const FIT_TONE = { "fits-gpu": "ok", "ram-help": "warn", "wont-run": "error" } as const;

/** A letter tile from the maker's initial (no logos). */
export function Monogram({ name, big, best }: { name: string; big?: boolean; best?: boolean }) {
  return (
    <span
      aria-hidden="true"
      className={cx(
        "flex shrink-0 items-center justify-center rounded-xl bg-stone-800 font-semibold text-stone-50",
        big ? "size-14 text-2xl" : "size-10 text-base",
        best && "ring-1 ring-ember-500",
      )}
    >
      {(name.trim()[0] ?? "?").toUpperCase()}
    </span>
  );
}

/** "35B" from a name such as "Qwen4 (35B)" or an id such as "Qwen4-35B-A3B". */
export function parametersOf(row: ModelRow): string | null {
  const m = /(\d+(?:\.\d+)?)\s*B\b/i.exec(`${row.name} ${row.id}`);
  return m ? `${m[1]}B parameters` : null;
}

function PcChips({ report, drive }: { report: HardwareReport | undefined; drive: DriveInfo | undefined }) {
  const gpu = report?.gpus[0];
  const gb = (b: number) => `${Math.round(b / 1024 ** 3)} GB`;
  const chips = [
    gpu ? { Icon: Cpu, text: `${gpu.name.replace(/^NVIDIA (GeForce )?/, "")} · ${Math.round(gpu.vramMib / 1024)} GB` } : null,
    report ? { Icon: MemoryStick, text: `RAM ${gb(report.ram.totalBytes)} · ${gb(report.ram.availableBytes)} free` } : null,
    drive ? { Icon: HardDrive, text: `Models drive · ${formatBytes(drive.freeBytes)} free` } : null,
  ].filter((c): c is NonNullable<typeof c> => c !== null);
  if (chips.length === 0) return null;
  return (
    <ul aria-label="This PC" className="m-0 flex list-none flex-wrap gap-2 p-0">
      {chips.map(({ Icon, text }) => (
        <li key={text} className="inline-flex items-center gap-1.5 rounded-full border border-stone-800 px-3 py-1 text-xs text-text-secondary">
          <Icon size={13} aria-hidden="true" />
          {text}
        </li>
      ))}
    </ul>
  );
}

export interface DetailProps {
  row: ModelRow;
  report: HardwareReport | undefined;
  drive: DriveInfo | undefined;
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
  /** 0.8.3: community versions of this model (changed or repackaged by other people), and how to open one. */
  versions?: ModelRow[];
  onSelectVersion?: (id: string) => void;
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

/** 0.8.3: the versions folded under a model in the list, most downloaded first, each opening its own page. */
function VersionsSection({ versions, onSelect }: { versions: ModelRow[]; onSelect: (id: string) => void }) {
  const [all, setAll] = useState(false);
  const sorted = [...versions].sort((a, b) => (b.downloads ?? 0) - (a.downloads ?? 0));
  const shown = all ? sorted : sorted.slice(0, 8);
  return (
    <section aria-label="Community versions" className="flex flex-col gap-2">
      <h3 className="m-0 text-base font-semibold text-stone-50">Community versions ({versions.length})</h3>
      <p className="m-0 text-[13px] text-text-secondary">
        Other people's changed or repackaged copies of this model, for example with refusals removed or packed smaller. Onyx Studio can't vouch for them.
      </p>
      <ul className="m-0 flex list-none flex-col p-0">
        {shown.map((v) => (
          <li key={v.id} className="border-b border-stone-850 last:border-b-0">
            <button type="button" onClick={() => onSelect(v.id)} className="flex min-h-11 w-full cursor-pointer items-center gap-3 border-0 bg-transparent px-1 text-left text-inherit hover:bg-stone-900">
              <span className="flex min-w-0 flex-1 flex-col">
                <span className="truncate text-[13px] font-semibold text-stone-50">{v.name}</span>
                <span className="truncate text-xs text-text-secondary">{v.maker}</span>
              </span>
              <span className="shrink-0 text-xs tabular-nums text-stone-200">{v.bytes > 0 ? formatBytes(v.bytes) : "–"}</span>
            </button>
          </li>
        ))}
      </ul>
      {sorted.length > 8 ? (
        <Button variant="ghost" className="self-start" onClick={() => setAll(!all)}>
          {all ? "Show fewer" : `Show all ${sorted.length}`}
        </Button>
      ) : null}
    </section>
  );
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

/** The right-hand pane: this PC, the model, the download card, what it can do, technical details. */
export function ModelDetail({ row: r, report, drive, packFile, onPack, busy, onDownload, onPause, onCancel, onStartChat, onDelete, onOpenFolder, onBack, updateDownload, onUpdate, versions = [], onSelectVersion }: DetailProps) {
  const [tech, setTech] = useState(false);
  const { openLink, dialog: linkDialog } = useLinkPrompt();
  const repo = r.catalog?.repo ?? "";
  // Neither query holds up the page: the version list and the facts fill in when they arrive.
  const packFits = useQuery({ queryKey: ["pack-fits", r.id], queryFn: () => getPackFits(r.id), enabled: !!r.catalog, staleTime: 60_000 });
  const hf = useQuery({ queryKey: ["hf-details", repo], queryFn: () => getHfDetails(repo), enabled: repo !== "", staleTime: 60 * 60_000, retry: false });
  const info = hf.data?.info ?? null;
  const packs = r.catalog?.packs ?? [];
  const pack = packs.find((p) => p.file === packFile) ?? packs[0];
  const params = parameterText(info?.parameters) ?? parametersOf(r);
  const task = info?.task ?? r.catalog?.task ?? null;
  const baseModel = info?.baseModel ?? r.catalog?.baseModel ?? null;
  const chips = chipAbilities(r.abilities, info?.abilities);
  const downloading = r.state === "downloading" || r.state === "paused";
  const dl = r.download;
  // A community file with no published checksum can't be verified, so it isn't offered.
  const noChecksum = r.source === "community" && !!pack && pack.parts.some((f) => !f.sha256);

  return (
    <article aria-label={r.name} className="flex min-w-0 flex-col gap-5 p-5 md:p-7">
      {linkDialog}
      {onBack ? (
        <div className="min-[900px]:hidden">
          <Button variant="ghost" size="sm" onClick={onBack} leading={<ArrowLeft size={14} aria-hidden="true" />}>
            Back
          </Button>
        </div>
      ) : null}
      <PcChips report={report} drive={drive} />

      <header className="flex items-center gap-4">
        <Monogram name={r.maker || r.name} big best={r.best} />
        <div className="flex min-w-0 flex-col gap-1.5">
          <span className="flex flex-wrap items-center gap-2">
            <h2 className="m-0 text-2xl font-semibold text-stone-50">{r.name}</h2>
            {r.best ? <Badge tone="ember">Best fit for this PC</Badge> : null}
          </span>
          <span className="text-[13px] text-text-secondary">{[r.maker, params].filter(Boolean).join(" · ")}</span>
        </div>
      </header>

      {task || chips.length > 0 || baseModel ? (
        <ul aria-label="Tags" className="m-0 flex list-none flex-wrap items-center gap-1.5 p-0">
          {task ? (
            <li>
              <span className="inline-block rounded-full border border-stone-700 px-2.5 py-0.5 text-xs text-stone-50">{task}</span>
            </li>
          ) : null}
          {chips.map((a) => (
            <AbilityChip key={a} ability={a} />
          ))}
          {baseModel ? (
            <li>
              <button type="button" onClick={() => openLink(`${HF}/${baseModel}`)} className="inline-flex min-h-6 cursor-pointer items-center gap-1 rounded-full border-0 bg-transparent p-0 px-1 text-xs text-text-secondary hover:text-stone-50">
                Base <span className="text-ember-400">{baseModel}</span>
              </button>
            </li>
          ) : null}
        </ul>
      ) : null}

      {info ? (
        <dl aria-label="Hugging Face facts" className="m-0 flex flex-wrap gap-x-5 gap-y-1 text-[13px]">
          {[
            ["Downloads", count(info.downloads)],
            ["Likes", count(info.likes)],
            ["Updated", info.lastModified ? new Date(info.lastModified).toLocaleDateString("en-US", { year: "numeric", month: "short", day: "numeric" }) : "–"],
            ["Licence", info.license ?? "Not stated"],
            ["Size", parameterText(info.parameters) ?? "Not stated"],
            ["Base model", info.baseModel ?? "Not stated"],
          ].map(([k, v]) => (
            <div key={k} className="flex gap-1.5">
              <dt className="text-text-secondary">{k}</dt>
              <dd className="m-0 text-stone-50">{v}</dd>
            </div>
          ))}
        </dl>
      ) : null}

      {r.catalog?.description ? <p className="m-0 leading-relaxed text-stone-200">{r.catalog.description}</p> : null}

      {r.update ? <UpdateNotice name={r.name} update={r.update} download={updateDownload} busy={busy} onUpdate={onUpdate} /> : null}

      {r.source === "community" ? (
        <section aria-label="Community upload" className="flex flex-col gap-1.5 rounded-xl border border-stone-700 bg-stone-900 p-4">
          <span className="flex flex-wrap items-center gap-2">
            <Badge tone="warn">Community</Badge>
            <span className="font-semibold text-stone-50">{COMMUNITY_LABEL}</span>
          </span>
          <span className="text-[13px] text-text-secondary">Uploaded by {r.maker}. Onyx Studio can&apos;t tell you what this model does or whether its maker can be trusted.</span>
          {pack ? (
            noChecksum ? (
              <span role="status" className="text-[13px] text-error">Hugging Face doesn&apos;t list a checksum for this file, so Onyx Studio can&apos;t check it and won&apos;t download it.</span>
            ) : (
              <span className="text-[13px] text-text-secondary">Downloads are still checked: Onyx Studio verifies each file&apos;s size and the SHA-256 checksum Hugging Face lists for it.</span>
            )
          ) : null}
        </section>
      ) : null}

      <section aria-label="Download" className="flex flex-col gap-3.5 rounded-xl border border-stone-850 bg-stone-900 p-4">
        {r.catalog && packs.length > 0 && !r.local && !downloading ? (
          <VersionPicker packs={packs} fits={packFits.data} value={pack?.file ?? ""} onChange={onPack} />
        ) : null}

        {r.fit ? (
          <div className="flex flex-wrap items-center gap-2.5">
            <Badge tone={FIT_TONE[r.fit]} icon={r.fit === "wont-run" ? <span aria-hidden="true">✕</span> : <Check size={12} aria-hidden="true" />}>
              {FIT_LABELS[r.fit]}
            </Badge>
            {r.fitWhy ? <span className="min-w-[220px] flex-1 basis-[220px] text-[13px] text-text-secondary">{r.fitWhy}</span> : null}
            {denseNote(r) ? <p className="m-0 basis-full text-[13px] text-text-secondary">{denseNote(r)}</p> : null}
          </div>
        ) : (
          <span className="text-[13px] text-text-secondary">Checking how it runs on this PC…</span>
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
            <Button variant="primary" size="lg" disabled={busy} aria-label={`Start chat with ${r.name}`} onClick={onStartChat}>
              {r.state === "loaded" ? "Open chat" : "Start chat"}
            </Button>
            <span className="text-[13px] text-text-secondary">{formatBytes(r.local.size)} on this PC</span>
            {/* Folders and deleting belong to the PC that holds the models, not to a phone. */}
            {isMobile() ? null : (
              <Menu
                label={<MoreHorizontal size={18} aria-hidden="true" />}
                ariaLabel={`More for ${r.name}`}
                align="right"
                triggerClassName="inline-flex h-9 w-9 items-center justify-center rounded-lg border border-stone-700 bg-transparent text-stone-200 hover:bg-stone-850"
                items={[
                  { id: "folder", label: "Open folder", onSelect: onOpenFolder },
                  { id: "delete", label: "Delete", danger: true, onSelect: onDelete },
                ]}
                className="ml-auto"
              />
            )}
          </div>
        ) : (
          <div>
            <Button variant="primary" size="lg" disabled={busy || !pack || noChecksum} aria-label={`Download ${r.name}`} onClick={onDownload}>
              {pack ? `Download ${formatBytes(pack.totalSize)}` : "Download"}
            </Button>
          </div>
        )}
      </section>

      {versions.length > 0 && onSelectVersion ? <VersionsSection versions={versions} onSelect={onSelectVersion} /> : null}

      {repo ? (
        <section aria-label="Model card section" className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="m-0 text-base font-semibold text-stone-50">Model card</h3>
            <Button variant="ghost" size="sm" onClick={() => openLink(`${HF}/${repo}`)} leading={<ExternalLink size={14} aria-hidden="true" />}>
              Open on Hugging Face
            </Button>
          </div>
          <button type="button" onClick={() => openLink(`${HF}/${repo}`)} className="inline-flex min-h-9 cursor-pointer items-center self-start border-0 bg-transparent p-0 text-[13px] text-ember-400 hover:text-ember-300">
            {repo}
          </button>
          {hf.isLoading ? <span className="text-[13px] text-text-secondary">Loading the latest from Hugging Face…</span> : null}
          {hf.isError ? <span className="text-[13px] text-text-secondary">Hugging Face details aren&apos;t available right now (are you offline?). The summary above comes from the model list.</span> : null}
          {hf.data?.stale ? <span className="text-[13px] text-text-secondary">Showing details saved earlier, because Hugging Face can&apos;t be reached.</span> : null}
          {hf.data?.card ? (
            <div aria-label="Model card" className="overflow-x-auto rounded-xl border border-stone-850 bg-stone-900 p-4 text-[13px]">
              <SafeMarkdown text={hf.data.card} base={`${HF}/${repo}/resolve/main/`} onLink={openLink} />
            </div>
          ) : hf.data && !hf.isError ? (
            <span className="text-[13px] text-text-secondary">This model doesn&apos;t have a model card on Hugging Face.</span>
          ) : null}
        </section>
      ) : null}

      <section aria-label="Technical details" className="flex flex-col gap-2">
        <button
          type="button"
          aria-expanded={tech}
          onClick={() => setTech(!tech)}
          className="inline-flex min-h-9 cursor-pointer items-center gap-1.5 self-start border-0 bg-transparent p-0 text-text-secondary hover:text-stone-50"
        >
          <ChevronDown size={14} aria-hidden="true" className={cx("transition-transform", !tech && "-rotate-90")} />
          Technical details
        </button>
        {tech ? (
          <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 text-[13px]">
            <dt className="text-text-secondary">Source</dt>
            <dd className="m-0 text-stone-50">{SOURCE_LABELS[r.source]}</dd>
            {r.catalog ? (
              <>
                <dt className="text-text-secondary">Repository</dt>
                <dd className="m-0 break-all text-stone-50">{r.catalog.repo}</dd>
                <dt className="text-text-secondary">Kind</dt>
                <dd className="m-0 text-stone-50">{r.catalog.kind === "moe" ? "Mixture of experts" : "Dense"}</dd>
                <dt className="text-text-secondary">Longest conversation</dt>
                <dd className="m-0 text-stone-50">{r.catalog.maxContext.toLocaleString("en-US")} tokens</dd>
              </>
            ) : null}
            {pack ? (
              <>
                <dt className="text-text-secondary">Version</dt>
                <dd className="m-0 text-stone-50">
                  {pack.quant} · {pack.parts.length} {pack.parts.length === 1 ? "file" : "files"}
                </dd>
              </>
            ) : null}
            {r.local ? (
              <>
                <dt className="text-text-secondary">On this PC</dt>
                <dd className="m-0 break-all text-stone-50">{r.local.path}</dd>
              </>
            ) : null}
          </dl>
        ) : null}
      </section>
    </article>
  );
}
