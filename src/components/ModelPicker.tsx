import { useEffect, useId, useRef, useState } from "react";
import { Link, useNavigate } from "react-router";
import { useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, CheckCircle2, ChevronDown, Download, XCircle } from "lucide-react";
import {
  addModelLink,
  getFit,
  getHardwareReport,
  getRouter,
  inspectLink,
  listCloudModels,
  listDownloads,
  listLocalModels,
  listProviders,
  getServerStatus,
  onDownload,
  startDownload,
  localModel,
  isMobile,
} from "../lib/api";
import type { Ability, CatalogModel, DownloadItem, FitBadge, ModelRef } from "../lib/api";
import { Badge } from "./Badge";
import { Button } from "./Button";
import { ErrorState } from "./ErrorState";
import { cx } from "./cx";
import { formatBytes } from "./format";
import { providerName, useModelDirectory } from "./useModelDirectory";
import { routerStatusOf } from "./routerModels";
import { toShownError } from "./toError";
import { findModel, shortId } from "../lib/catalogIds";

type Tab = "pc" | "get" | "cloud";

export interface ModelPickerProps {
  /** The current model; `null` shows `placeholder`. */
  value: ModelRef | null;
  onChange: (ref: ModelRef) => void;
  /** `header` is the compact button in the chat header; `field` is a full-width field (Projects). */
  variant?: "header" | "field";
  placeholder?: string;
  /** Which side the list opens towards. Default `right`. */
  align?: "left" | "right";
  /** Greys the button out (for example while an answer is being written). */
  disabled?: boolean;
  /** Says why a model can't be chosen here (it is shown greyed out with that reason), or `null` if it can. */
  unavailable?: (ref: ModelRef) => string | null;
}

const ABILITY_WORDS: Record<Ability, string> = {
  text: "text",
  pictures: "vision",
  video: "video",
  reasoning: "reasoning",
  tools: "tools",
  "long-documents": "long context",
};

function abilityText(model: CatalogModel): string {
  return model.abilities.map((a) => ABILITY_WORDS[a]).join(", ");
}

function capitalize(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

const FIT_TAG: Record<FitBadge, { label: string; tone: "ok" | "warn" | "error"; Icon: typeof CheckCircle2 }> = {
  "fits-gpu": { label: "Fits on GPU", tone: "ok", Icon: CheckCircle2 },
  "ram-help": { label: "RAM help", tone: "warn", Icon: AlertTriangle },
  "wont-run": { label: "Won't run", tone: "error", Icon: XCircle },
};

const HF_LINK = /^https?:\/\/huggingface\.co\//i;

/**
 * The model chooser: a button that opens a list with three tabs — On this PC, Get models, Cloud.
 * Local and cloud choices call `onChange` with a `ModelRef`; downloads start from the Get models tab.
 */
export function ModelPicker({ value, onChange, variant = "header", placeholder = "Choose a model", align = "right", disabled, unavailable }: ModelPickerProps) {
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<Tab>("pc");
  const root = useRef<HTMLDivElement>(null);
  const panelId = useId();
  const directory = useModelDirectory();
  const current = value ? directory.describe(value) : null;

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

  function pick(ref: ModelRef) {
    onChange(ref);
    setOpen(false);
  }

  // On a phone the list is a sheet from the bottom edge instead of a small popover.
  const sheet = isMobile();

  return (
    <div ref={root} className={cx("relative", variant === "field" && "w-full")}>
      {open && sheet ? <div aria-hidden="true" className="fixed inset-0 z-20 bg-black/60" onClick={() => setOpen(false)} /> : null}
      <button
        type="button"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-haspopup="dialog"
        disabled={disabled}
        onClick={() => setOpen(!open)}
        className={cx(
          "inline-flex min-h-10 cursor-pointer items-center gap-2.5 rounded-lg border px-3.5 text-stone-50 disabled:cursor-not-allowed disabled:opacity-50",
          variant === "header" ? "bg-stone-850" : "min-h-11 w-full justify-between bg-stone-950",
          open && variant === "header" ? "border-ember-500" : variant === "header" ? "border-stone-700" : "border-transparent",
        )}
      >
        <span className="min-w-0 truncate">
          {current ? (
            <>
              {current.name}{" "}
              <span className="text-text-secondary">{variant === "field" ? `· ${current.where.replace(/^On/, "on")}` : current.where}</span>
            </>
          ) : (
            <span className="text-text-secondary">{placeholder}</span>
          )}
        </span>
        <ChevronDown size={14} aria-hidden="true" className="shrink-0 text-text-secondary" />
      </button>
      {open ? (
        <div
          id={panelId}
          role="dialog"
          aria-label="Choose a model"
          className={cx(
            "z-30 flex flex-col gap-1.5 border border-stone-700 bg-stone-900 p-2.5 shadow-[0_16px_40px_rgba(0,0,0,0.45)]",
            sheet
              ? "fixed inset-x-0 bottom-0 max-h-[80dvh] overflow-auto rounded-t-2xl border-b-0 pb-[max(0.625rem,env(safe-area-inset-bottom))]"
              : cx("absolute top-full mt-2 w-[400px] max-w-[calc(100vw-2rem)] rounded-xl", align === "right" ? "right-0" : "left-0"),
          )}
        >
          <div role="tablist" aria-label="Where the model runs" className="flex gap-1 rounded-lg bg-stone-950 p-0.5">
            {(
              [
                ["pc", "On this PC"],
                ["get", "Get models"],
                ["cloud", "Cloud"],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                role="tab"
                aria-selected={tab === id}
                onClick={() => setTab(id)}
                className={cx(
                  "min-h-[34px] flex-1 cursor-pointer rounded-md border-0 text-[13px] font-semibold",
                  tab === id ? "bg-stone-800 text-stone-50" : "bg-transparent text-text-secondary",
                )}
              >
                {label}
              </button>
            ))}
          </div>
          {tab === "pc" ? <OnThisPc value={value} onPick={pick} unavailable={unavailable} /> : null}
          {tab === "get" ? <GetModels /> : null}
          {tab === "cloud" ? <Cloud value={value} onPick={pick} onNavigate={() => setOpen(false)} /> : null}
        </div>
      ) : null}
    </div>
  );
}

function Row({ name, note, selected, tag, action, onClick, disabledReason }: { name: string; note?: string; selected?: boolean; tag?: React.ReactNode; action?: React.ReactNode; onClick?: () => void; disabledReason?: string | null }) {
  const content = (
    <>
      <span className="flex min-w-0 flex-1 flex-col gap-0.5 text-left">
        <span className={cx("truncate text-stone-50", selected ? "font-semibold" : "font-normal")}>{name}</span>
        {note ? <span className="text-xs text-text-secondary">{note}</span> : null}
        {disabledReason ? <span className="text-xs text-text-secondary">{disabledReason}</span> : null}
      </span>
      {tag}
    </>
  );
  return (
    <div role="option" aria-selected={!!selected} aria-disabled={disabledReason ? true : undefined} className={cx("flex items-center gap-2.5 rounded-lg px-2.5 py-2", selected ? "bg-stone-850" : "bg-transparent", onClick && !disabledReason && "hover:bg-stone-850", disabledReason && "opacity-60")}>
      {onClick && !disabledReason ? (
        <button type="button" onClick={onClick} className="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 border-0 bg-transparent p-0 text-inherit">
          {content}
        </button>
      ) : (
        <div className="flex min-w-0 flex-1 items-center gap-2.5">{content}</div>
      )}
      {action}
    </div>
  );
}

function OnThisPc({ value, onPick, unavailable }: { value: ModelRef | null; onPick: (r: ModelRef) => void; unavailable?: (r: ModelRef) => string | null }) {
  const local = useQuery({ queryKey: ["local-models"], queryFn: listLocalModels });
  const server = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus });
  const router = useQuery({ queryKey: ["router"], queryFn: getRouter, staleTime: 10_000 });
  const { catalog } = useModelDirectory();

  if (local.isError) return <ErrorState message={toShownError(local.error).message} fixLabel="Try again" onFix={() => void local.refetch()} />;
  if (local.isLoading) return <p className="m-0 px-2.5 py-3 text-text-secondary">Looking for your models…</p>;
  const models = local.data ?? [];
  const alias = server.data?.state === "running" ? (server.data.model ?? "").toLowerCase() : "";
  return (
    <>
      <div role="listbox" aria-label="Models on this PC" className="flex flex-col gap-0.5">
        {models.length === 0 ? <p className="m-0 px-2.5 py-3 text-text-secondary">No models on this PC yet. Open “Get models” to download one.</p> : null}
        {models.map((m) => {
          const entry = m.catalogId ? findModel(catalog, m.catalogId) : undefined;
          const name = entry?.name ?? m.file;
          const loaded = alias !== "" && !!entry && shortId(entry.id).toLowerCase().startsWith(alias);
          // P39: with several models kept ready, picking one switches at once (no restart): Basalt's router answers
          // for the model by name and wakes it if it sleeps.
          const kept = routerStatusOf(router.data, m, server.data?.state === "running" || server.data?.state === "asleep");
          if (kept) {
            const here = !!value && value.provider === "local" && (value.model === kept.alias || (kept.ready && value.model === "" && loaded));
            return (
              <Row
                key={m.id}
                name={name}
                note={kept.ready ? "Ready now · switches at once" : "Sleeping · wakes when you pick it"}
                selected={here}
                tag={<span className={cx("text-xs font-semibold", kept.ready ? "text-ember-400" : "text-text-secondary")}>{kept.ready ? "Ready" : "Wakes when picked"}</span>}
                onClick={() => onPick(localModel(kept.alias))}
              />
            );
          }
          const selected = !!value && value.provider === "local" && (value.model === m.id || value.model === m.catalogId || (loaded && (value.model === "" || value.model.toLowerCase() === alias)));
          const ref = localModel(loaded ? "" : (m.catalogId ?? m.id));
          return (
            <Row
              key={m.id}
              name={name}
              note={entry ? capitalize(abilityText(entry)) : formatBytes(m.size)}
              disabledReason={unavailable?.(ref) ?? null}
              selected={selected}
              tag={<span className={cx("text-xs font-semibold", loaded ? "text-ember-400" : "text-text-secondary")}>{loaded ? "Loaded" : "Loads in ~20 s"}</span>}
              onClick={() => onPick(ref)}
            />
          );
        })}
      </div>
      <FooterLink to="/models">Manage models on this PC</FooterLink>
    </>
  );
}

function FooterLink({ to, children, onClick }: { to: string; children: React.ReactNode; onClick?: () => void }) {
  return (
    <Link to={to} onClick={onClick} className="mt-1 border-t border-stone-850 px-2 pb-0.5 pt-2 text-[13px]">
      {children}
    </Link>
  );
}

function GetModels() {
  const queryClient = useQueryClient();
  const [search, setSearch] = useState("");
  const { catalog } = useModelDirectory();
  const local = useQuery({ queryKey: ["local-models"], queryFn: listLocalModels });
  const hardware = useQuery({ queryKey: ["hardware"], queryFn: () => getHardwareReport(), staleTime: 60_000 });
  const downloads = useQuery({ queryKey: ["downloads"], queryFn: listDownloads, refetchInterval: 3000 });

  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    void onDownload((d: DownloadItem) => {
      queryClient.setQueryData<DownloadItem[]>(["downloads"], (old = []) => [...old.filter((x) => x.id !== d.id), d]);
      if (d.state === "done") void queryClient.invalidateQueries({ queryKey: ["local-models"] });
    }).then((unsub) => {
      if (cancelled) unsub();
      else off = unsub;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, [queryClient]);

  const navigate = useNavigate();
  const have = new Set((local.data ?? []).map((m) => (m.catalogId ? (findModel(catalog, m.catalogId)?.id ?? m.catalogId) : null)).filter(Boolean));
  const q = search.trim().toLowerCase();
  const isLink = HF_LINK.test(search.trim());
  const shown = catalog.filter((m) => !have.has(m.id) && (isLink || q === "" || `${m.name} ${m.maker} ${m.id}`.toLowerCase().includes(q)));
  const fits = useQueries({ queries: shown.map((m) => ({ queryKey: ["fit", m.id], queryFn: () => getFit(m.id), staleTime: 60_000 })) });
  const gpu = hardware.data?.gpus[0]?.name.replace(/^NVIDIA\s+(GeForce\s+)?/i, "") ?? "";

  const start = useMutation({
    mutationFn: (m: CatalogModel) => startDownload(m.id, m.packs[0].file),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["downloads"] }),
  });
  const link = useQuery({ queryKey: ["inspect-link", search.trim()], queryFn: () => inspectLink(search.trim()), enabled: isLink });
  const add = useMutation({
    mutationFn: () => addModelLink(search.trim()),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["catalog"] }),
  });

  return (
    <>
      <div className="flex flex-col gap-1.5">
        <label htmlFor="model-search" className="sr-only">
          Search models to download
        </label>
        <input
          id="model-search"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          placeholder="Search, or paste a Hugging Face link"
          className="min-h-[38px] rounded-lg border border-stone-700 bg-stone-950 px-3 text-stone-50"
        />
        {isLink ? (
          <div className="flex flex-col gap-2 rounded-lg bg-stone-850 p-2.5">
            {link.isLoading ? <span className="text-text-secondary">Looking at that link…</span> : null}
            {link.isError ? <ErrorState message={toShownError(link.error).message} /> : null}
            {link.data ? <span className="text-stone-50">{link.data.message}</span> : null}
            {link.data && link.data.packs.length > 0 && !link.data.ggufOnly ? (
              add.isSuccess ? (
                <span className="text-ok">Added. Find it in Models to download it.</span>
              ) : (
                <Button size="sm" variant="primary" className="self-start" disabled={add.isPending} onClick={() => add.mutate()}>
                  Add to my models
                </Button>
              )
            ) : null}
            {add.isError ? <ErrorState message={toShownError(add.error).message} fixLabel="Try again" onFix={() => add.mutate()} /> : null}
          </div>
        ) : (
          <span className="px-2 pt-1 text-xs font-semibold text-text-secondary">{q ? "Results" : gpu ? `Recommended for your ${gpu}` : "Recommended for your PC"}</span>
        )}
      </div>
      {!isLink ? (
        <div role="listbox" aria-label="Models to download" className="flex max-h-72 flex-col gap-0.5 overflow-auto">
          {shown.length === 0 ? <p className="m-0 px-2.5 py-3 text-text-secondary">{q ? "Nothing matches that search." : "You have everything we recommend. Browse all models for more."}</p> : null}
          {shown.map((m, i) => {
            const fit = fits[i]?.data;
            const dl = (downloads.data ?? []).find((d) => d.modelId === m.id && d.state !== "done" && d.state !== "cancelled");
            const tag = fit ? FIT_TAG[fit.badge] : null;
            const pct = dl ? Math.round((dl.doneBytes / Math.max(dl.totalSize, 1)) * 100) : 0;
            return (
              <Row
                key={m.id}
                name={m.name}
                note={`${formatBytes(m.packs[0]?.totalSize ?? 0)} · ${abilityText(m)}`}
                tag={
                  dl ? (
                    <span className="text-xs font-semibold text-ember-400">{dl.state === "paused" ? `Paused at ${pct}%` : `${pct}% downloading`}</span>
                  ) : tag ? (
                    <Badge tone={tag.tone} icon={<tag.Icon size={12} aria-hidden="true" />}>
                      {tag.label}
                    </Badge>
                  ) : null
                }
                action={
                  dl ? null : m.source === "community" ? (
                    // Community uploads are reviewed (and the one-time warning is shown) on the Models screen.
                    <Button variant="ghost" size="sm" aria-label={`Review ${m.name} in Models`} onClick={() => void navigate("/models")}>
                      Review
                    </Button>
                  ) : (
                    <Button variant="primary" iconOnly className="size-[34px] min-h-0 px-0" aria-label={`Download ${m.name}`} disabled={fit?.badge === "wont-run" || start.isPending} onClick={() => start.mutate(m)}>
                      <Download size={16} aria-hidden="true" />
                    </Button>
                  )
                }
              />
            );
          })}
        </div>
      ) : null}
      {start.isError ? <ErrorState message={toShownError(start.error).message} fixLabel="Try again" onFix={() => start.reset()} /> : null}
      <FooterLink to="/models">Browse all models with filters</FooterLink>
    </>
  );
}

const CLOUD_KINDS = ["anthropic", "openai", "gemini"] as const;

function Cloud({ value, onPick, onNavigate }: { value: ModelRef | null; onPick: (r: ModelRef) => void; onNavigate: () => void }) {
  const navigate = useNavigate();
  const providers = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const connected = (providers.data ?? []).filter((p) => p.connected);
  const lists = useQueries({ queries: connected.map((p) => ({ queryKey: ["cloud-models", p.id], queryFn: () => listCloudModels(p.id) })) });
  const missing = CLOUD_KINDS.filter((k) => !connected.some((p) => p.id === k));

  if (providers.isError) return <ErrorState message={toShownError(providers.error).message} fixLabel="Try again" onFix={() => void providers.refetch()} />;
  return (
    <>
      <span className="px-2 pt-1 text-xs font-semibold text-text-secondary">Paid per use · sends your chat to the company</span>
      <div role="listbox" aria-label="Cloud models" className="flex max-h-72 flex-col gap-0.5 overflow-auto">
        {connected.flatMap((p, i) =>
          (lists[i]?.data ?? []).map((m) => (
            <Row
              key={`${p.id}/${m.id}`}
              name={m.name}
              note={`${providerName(p.id, connected)} · your key`}
              selected={!!value && value.provider === m.provider && value.model === m.id}
              tag={<Badge tone="ok">Connected</Badge>}
              onClick={() => onPick({ provider: m.provider, model: m.id })}
            />
          )),
        )}
        {missing.map((k) => (
          <Row
            key={k}
            name={providerName(k)}
            note={k === "gemini" ? "Google" : "Needs your key"}
            tag={<span className="text-xs font-semibold text-text-secondary">Add a key</span>}
            onClick={() => {
              onNavigate();
              void navigate("/settings?tab=cloud");
            }}
          />
        ))}
      </div>
      <FooterLink to="/settings?tab=cloud" onClick={onNavigate}>
        Manage cloud keys in Settings
      </FooterLink>
    </>
  );
}
