import { useEffect, useId, useMemo, useRef, useState } from "react";
import { Link } from "react-router";
import { useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronDown, ChevronUp, Cloud, Cpu, Download, Search, SlidersHorizontal } from "lucide-react";
import { getFit, getRouter, getServerStatus, getSettings, isMobile, listCloudModels, listLocalModels, listProviders, localModel, saveSettings } from "../../lib/api";
import type { ConversationLength, ModelRef, Settings, Thinking } from "../../lib/api";
import { cx, formatBytes, providerName, useModalFocus, useModelDirectory } from "../../components";
import { routerStatusOf } from "../../components/routerModels";
import { findModel, shortId } from "../../lib/catalogIds";
import { Seg } from "../models/FilterBar";
import { usePrefs } from "./prefs";

const FIT_DOT = { "fits-gpu": "bg-ok", "ram-help": "bg-ember-300", "wont-run": "bg-error" } as const;
const FIT_WORDS = { "fits-gpu": "full speed", "ram-help": "RAM help", "wont-run": "won't run" } as const;
const LENGTHS: { id: ConversationLength; label: string }[] = [
  { id: "standard", label: "Standard" },
  { id: "long", label: "Long" },
  { id: "longest", label: "Longest" },
];
const THINKING: { id: Thinking; label: string }[] = [
  { id: "off", label: "Off" },
  { id: "quick", label: "Quick" },
  { id: "deep", label: "Deep" },
];

export interface ComposerModelProps {
  value: ModelRef;
  onChange: (ref: ModelRef) => void;
  disabled?: boolean;
  /** The list opens below the box on a centred new chat (no room above) and above it in a running chat. */
  placement: "below" | "above";
  /** The model that is loading now, and how far it is (null when unknown). */
  loading: { name: string; percent: number | null } | null;
}

/** The pill inside the message box: the model for this chat, its state, and a searchable list to change it. */
export function ComposerModel({ value, onChange, disabled, placement, loading }: ComposerModelProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [settings, setSettings] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const panelId = useId();
  // Phones, and any window narrower than 640 px, get the bottom sheet (a popover would run off the screen).
  const [narrow, setNarrow] = useState(() => typeof window.matchMedia === "function" && window.matchMedia("(max-width: 639px)").matches);
  useEffect(() => {
    if (typeof window.matchMedia !== "function") return;
    const mq = window.matchMedia("(max-width: 639px)");
    const on = () => setNarrow(mq.matches);
    mq.addEventListener?.("change", on);
    return () => mq.removeEventListener?.("change", on);
  }, []);
  const sheet = isMobile() || narrow;
  const directory = useModelDirectory();
  const local = useQuery({ queryKey: ["local-models"], queryFn: listLocalModels });
  const server = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus });
  const router = useQuery({ queryKey: ["router"], queryFn: getRouter, staleTime: 10_000 });
  const providers = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const connected = (providers.data ?? []).filter((p) => p.connected);
  const cloudLists = useQueries({ queries: connected.map((p) => ({ queryKey: ["cloud-models", p.id], queryFn: () => listCloudModels(p.id) })) });
  const serverUp = server.data?.state === "running" || server.data?.state === "asleep";
  const alias = server.data?.state === "running" ? (server.data.model ?? "").toLowerCase() : "";
  const lastModel = usePrefs((st) => st.lastModel);
  // A chat that says "whatever runs" (empty local model) shows the model that is running, or else the last one used.
  const unnamed = value.provider === "local" && value.model === "";
  const useLast = unnamed && alias === "" && lastModel?.provider === "local" && lastModel.model !== "";
  const current = directory.describe(useLast ? lastModel : value);

  const items = useMemo(
    () =>
      (local.data ?? []).map((m) => {
        const entry = m.catalogId ? findModel(directory.catalog, m.catalogId) : undefined;
        const loaded = alias !== "" && !!entry && shortId(entry.id).toLowerCase().startsWith(alias);
        const kept = routerStatusOf(router.data, m, serverUp);
        return { m, entry, loaded, kept, name: entry?.name ?? m.name ?? m.file.replace(/\.basalt$/i, "") };
      }),
    [local.data, directory.catalog, alias, router.data, serverUp],
  );
  const fits = useQueries({ queries: items.map((i) => ({ queryKey: ["fit", i.entry?.id ?? ""], queryFn: () => getFit(i.entry?.id ?? ""), enabled: !!i.entry, staleTime: 60_000 })) });

  const q = query.trim().toLowerCase();
  const rows = items
    .map((i, n) => ({ ...i, fit: fits[n]?.data?.badge ?? null }))
    .filter((i) => !q || i.name.toLowerCase().includes(q));
  const cloud = connected.flatMap((p, i) => (cloudLists[i]?.data ?? []).map((m) => ({ p, m }))).filter(({ m }) => !q || m.name.toLowerCase().includes(q));

  const sheetRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  // Phone sheet: focus moves in, stays in, Esc closes, and focus returns to the pill.
  // (Done gets focus, not the search box, so the phone keyboard doesn't cover the list.)
  const doneRef = useRef<HTMLButtonElement>(null);
  useModalFocus(sheetRef, open && sheet, () => setOpen(false), doneRef);
  // Desktop list: typing goes straight to the search box.
  useEffect(() => {
    if (open && !sheet) searchRef.current?.focus();
  }, [open, sheet]);

  useEffect(() => {
    if (!open || sheet) return;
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
  }, [open, sheet]);

  function pick(ref: ModelRef) {
    onChange(ref);
    setOpen(false);
  }

  // A chat remembers its model; if that model was deleted since, say so instead of pretending it is there.
  const key = value.provider === "local" ? value.model.toLowerCase() : "";
  const missing =
    key !== "" &&
    local.isSuccess &&
    key !== alias &&
    !items.some(
      (i) =>
        i.m.id.toLowerCase() === key ||
        i.m.catalogId?.toLowerCase() === key ||
        i.kept?.alias.toLowerCase() === key ||
        (!!i.entry && (findModel(directory.catalog, value.model)?.id === i.entry.id || shortId(i.entry.id).toLowerCase().startsWith(key))) ||
        i.m.file.toLowerCase().startsWith(key),
    );
  const state = missing ? "Not on this PC" : loading ? `Loading${loading.percent != null ? ` ${loading.percent}%` : ""}` : server.data?.state === "asleep" ? "Asleep" : current.cloud ? "Cloud" : serverUp ? "Ready" : "Stopped";

  const list = (
    <>
      <div role="listbox" aria-label="Models on this PC" className="flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto p-1.5">
        {missing ? (
          <p role="status" className="m-0 mx-1 mb-1 mt-1.5 rounded-lg bg-stone-850 px-2.5 py-2 text-[13px] text-stone-50">
            {current.name} isn&apos;t on this PC any more. Pick another model for this chat.
          </p>
        ) : null}
        <span className="px-2.5 pb-1.5 pt-2 text-xs font-semibold text-text-secondary">On this PC</span>
        {local.isLoading ? <p className="m-0 px-2.5 py-3 text-text-secondary">Looking for your models…</p> : null}
        {!local.isLoading && rows.length === 0 ? <p className="m-0 px-2.5 py-3 text-text-secondary">{q ? "No model here matches that." : "No models on this PC yet. Use “Get more models” below."}</p> : null}
        {rows.map(({ m, entry, loaded, kept, name, fit }) => {
          const sel = value.provider === "local" && (kept ? value.model === kept.alias || (kept.ready && value.model === "" && loaded) : value.model === m.id || value.model === m.catalogId || (loaded && (value.model === "" || value.model.toLowerCase() === alias)));
          const isLoadingThis = !!loading && loading.name === name;
          const badge = isLoadingThis ? `Loading${loading?.percent != null ? ` ${loading.percent}%` : ""}` : kept ? (kept.ready ? "Ready" : "") : loaded ? "Loaded" : "";
          const ref = kept ? localModel(kept.alias) : localModel(loaded ? "" : (m.catalogId ?? m.id));
          const meta = [formatBytes(m.size), fit ? FIT_WORDS[fit] : entry ? "checking fit" : ""].filter(Boolean).join(" · ");
          return (
            <button key={m.id} type="button" role="option" aria-selected={sel} onClick={() => pick(ref)} className={cx("flex min-h-12 w-full cursor-pointer items-center gap-2.5 rounded-lg border-0 px-2.5 py-1.5 text-left text-stone-50", sel ? "bg-stone-850" : "bg-transparent hover:bg-stone-850")}>
              <span aria-hidden="true" className={cx("size-2 shrink-0 rounded-full", fit ? FIT_DOT[fit] : "bg-stone-600")} />
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className={cx("truncate text-sm", sel ? "font-semibold" : "font-normal")}>{name}</span>
                <span className="text-xs text-text-secondary">{meta}</span>
              </span>
              {badge ? <span className={cx("shrink-0 rounded-full px-2 py-0.5 text-xs font-semibold", badge === "Ready" ? "bg-stone-850 text-stone-200" : "bg-[#3a2716] text-ember-300")}>{badge}</span> : null}
            </button>
          );
        })}
        {cloud.length > 0 ? (
          <>
            <span className="flex items-center gap-2 px-2.5 pb-1.5 pt-3.5 text-xs font-semibold text-text-secondary">
              Cloud
              <span className="rounded-full bg-[#2b2520] px-[7px] py-px font-medium text-[#ffd8b0]">Paid · leaves this PC</span>
            </span>
            {cloud.map(({ p, m }) => (
              <button key={`${p.id}/${m.id}`} type="button" role="option" aria-selected={value.provider === m.provider && value.model === m.id} onClick={() => pick({ provider: m.provider, model: m.id })} className={cx("flex min-h-12 w-full cursor-pointer items-center gap-2.5 rounded-lg border-0 px-2.5 py-1.5 text-left text-stone-50", value.provider === m.provider && value.model === m.id ? "bg-stone-850" : "bg-transparent hover:bg-stone-850")}>
                <Cloud size={14} aria-hidden="true" className="shrink-0 text-text-secondary" />
                <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="truncate text-sm">{m.name}</span>
                  <span className="text-xs text-text-secondary">{providerName(p.id, connected)} · your key · charged per message</span>
                </span>
              </button>
            ))}
          </>
        ) : null}
      </div>
      {settings ? <LoadSettings name={current.name} /> : null}
      <div className="flex flex-col gap-0.5 border-t border-stone-850 p-1.5">
        <Link to="/models" onClick={() => setOpen(false)} className="flex h-9 w-full items-center gap-2 whitespace-nowrap rounded-lg bg-stone-850 px-2.5 text-[13px] text-stone-50 no-underline hover:bg-stone-800">
          <Download size={14} aria-hidden="true" />
          Get more models
        </Link>
        <Link to="/settings?tab=cloud" onClick={() => setOpen(false)} className="flex h-9 w-full items-center gap-2 whitespace-nowrap rounded-lg px-2.5 text-[13px] text-stone-200 no-underline hover:bg-stone-850">
          <Cloud size={14} aria-hidden="true" />
          Connect a cloud model
        </Link>
        <button type="button" aria-expanded={settings} onClick={() => setSettings(!settings)} className={cx("flex h-9 w-full cursor-pointer items-center gap-2 whitespace-nowrap rounded-lg border-0 px-2.5 text-[13px] text-stone-200", settings ? "bg-stone-850" : "bg-transparent hover:bg-stone-850")}>
          <SlidersHorizontal size={15} aria-hidden="true" />
          Load settings…
        </button>
      </div>
    </>
  );

  const search = (
    <div className="relative flex items-center border-b border-stone-850 p-2.5">
      <label htmlFor={`${panelId}-q`} className="sr-only">
        Search your models
      </label>
      <Search size={16} aria-hidden="true" className="pointer-events-none absolute left-[22px] text-text-secondary" />
      <input ref={searchRef} id={`${panelId}-q`} type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search your models" className="h-10 w-full rounded-lg border-0 bg-[#232630] pl-9 pr-3 text-sm text-stone-50" />
    </div>
  );

  // While a model loads, the pill already names it (the chat switches to it once it is ready).
  const shownName = loading ? loading.name : current.name;
  const Chev = placement === "above" ? ChevronUp : ChevronDown;
  return (
    <div ref={root} className="relative">
      <button
        type="button"
        aria-haspopup={sheet ? "dialog" : "listbox"}
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-label={`Model: ${shownName}, ${state}. Change model`}
        disabled={disabled}
        onClick={() => setOpen(!open)}
        className={cx("inline-flex h-8 max-w-[220px] cursor-pointer items-center gap-1.5 rounded-lg border-0 px-2.5 text-xs text-stone-50 hover:bg-stone-850 disabled:cursor-not-allowed disabled:opacity-50", open ? "bg-stone-850" : "bg-transparent")}
      >
        <Cpu size={15} aria-hidden="true" className={cx("shrink-0", missing ? "text-error" : "text-text-secondary")} />
        <span className="truncate">{shownName}</span>
        <Chev size={12} aria-hidden="true" className="shrink-0 text-text-secondary" />
      </button>
      {open && !sheet ? (
        <div
          id={panelId}
          role="dialog"
          aria-label="Choose a model"
          className={cx("absolute right-0 z-30 flex w-[480px] max-w-[calc(100vw-1.5rem)] flex-col overflow-hidden rounded-[14px] border border-stone-700 bg-stone-900 shadow-[0_20px_48px_rgba(0,0,0,0.5)]", placement === "above" ? "bottom-[calc(100%+8px)] max-h-[min(640px,calc(100vh-8rem))]" : "top-[calc(100%+8px)] max-h-[440px]")}
        >
          {search}
          {list}
        </div>
      ) : null}
      {open && sheet ? (
        <div className="fixed inset-0 z-40 flex flex-col justify-end bg-[rgba(8,9,11,0.66)]" onClick={() => setOpen(false)}>
          <div ref={sheetRef} id={panelId} role="dialog" aria-modal="true" aria-labelledby={`${panelId}-h`} onClick={(e) => e.stopPropagation()} className="flex max-h-[88%] flex-col rounded-t-[20px] bg-stone-900 pb-[env(safe-area-inset-bottom)] motion-safe:animate-[sheet-up_180ms_ease-out] shadow-[0_-1px_0_var(--color-stone-700),0_-12px_32px_rgba(0,0,0,0.4)]">
            <div className="flex flex-none flex-col items-center px-2 pt-2">
              <span aria-hidden="true" className="h-[5px] w-9 rounded-full bg-stone-600" />
              <div className="grid h-12 grid-cols-[64px_minmax(0,1fr)_64px] items-center self-stretch">
                <span />
                <h2 id={`${panelId}-h`} className="m-0 text-center text-[17px] font-semibold text-stone-50">Choose a model</h2>
                <button ref={doneRef} type="button" onClick={() => setOpen(false)} className="h-11 cursor-pointer justify-self-end border-0 bg-transparent px-2 text-[15px] font-semibold text-ember-400">
                  Done
                </button>
              </div>
            </div>
            {search}
            {list}
          </div>
        </div>
      ) : null}
    </div>
  );
}

/** "Load settings…": the Simple settings (conversation length, thinking, save memory). */
function LoadSettings({ name }: { name: string }) {
  const qc = useQueryClient();
  const settings = useQuery({ queryKey: ["settings"], queryFn: getSettings });
  const save = useMutation({
    mutationFn: (next: Settings) => saveSettings({ ...next, simpleByHand: true }),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ["settings"] }),
  });
  const s = settings.data;
  if (!s) return <p className="m-0 border-t border-stone-850 px-4 py-3 text-text-secondary" aria-busy="true">Loading settings…</p>;
  const set = (patch: Partial<Settings["simple"]>) => save.mutate({ ...s, simple: { ...s.simple, ...patch } });
  return (
    <div aria-label="Load settings" className="flex flex-col gap-3 border-t border-stone-850 bg-[#191b21] px-4 py-3">
      <span className="text-xs text-text-secondary">For {name}. They apply the next time the model loads.</span>
      <label className="flex items-center gap-2.5 text-[13px] text-stone-50">
        <span className="flex-1">Conversation length</span>
        <select value={s.simple.conversationLength} onChange={(e) => set({ conversationLength: e.target.value as ConversationLength })} className="h-[34px] rounded-lg border border-stone-700 bg-[#232630] px-2 text-[13px] text-stone-50">
          {LENGTHS.map((o) => (
            <option key={o.id} value={o.id}>{o.label}</option>
          ))}
        </select>
      </label>
      <div className="flex items-center gap-2.5 text-[13px] text-stone-50">
        <span className="flex-1">Thinking</span>
        <Seg label="Thinking" options={THINKING} value={s.simple.thinking} onChange={(thinking) => set({ thinking })} />
      </div>
      <label className="flex cursor-pointer items-center gap-2.5 text-[13px] text-stone-50">
        <span className="flex flex-1 flex-col gap-0.5">
          Save memory
          <span className="text-xs text-text-secondary">Fits longer chats on the card, with no noticeable quality loss</span>
        </span>
        <input type="checkbox" checked={s.simple.saveMemory} onChange={(e) => set({ saveMemory: e.target.checked })} className="size-[18px] accent-ember-500" />
      </label>
    </div>
  );
}
