import { useEffect, useMemo, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getTransportMode, isMobile, clearTrustedSites, getBasaltConfig, getMemoryAdvice, getServerStatus, getTrustedSites, getSettings, loadTrustedSites, localModel, previewSettings, saveSettings, startServer, stopServer } from "../../lib/api";
import type { ConversationLength, Settings, Thinking } from "../../lib/api";
import { Button, Card, Dialog, ErrorState, Select, cx, toShownError, useModelDirectory } from "../../components";
import type { ShownError } from "../../components";
import {
  ADVANCED_ROWS,
  BUILT_IN_PRESETS,
  GUARD_RAILS,
  GUARD_TEXT,
  addUserPreset,
  applyPreset,
  contextLines,
  isDirty,
  presetNameError,
  removeUserPreset,
  restoreUserPreset,
  showRow,
  withOverride,
} from "./advanced";
import { AnswerFormatRow } from "./AnswerFormatRow";
import { BasaltUpdateAdvanced } from "./BasaltUpdateAdvanced";
import { ServerModeAdvanced } from "./ServerModeAdvanced";
import { ReadAloudRow, SpeechModelRow } from "./VoiceAdvanced";
import { KeepReady } from "./KeepReady";
import { MemorySplitBar } from "./MemorySplitBar";
import { MoreSpeed } from "./MoreSpeed";
import { Choice, Note, SettingRow, SwitchRow, inputClass } from "./ui";
import { UpdatesCard } from "./UpdatesCard";
import { usePrefs } from "../chat/prefs";

const GUARD_DOT = { ok: "bg-ok", warn: "bg-ember-300", error: "bg-error" } as const;
const LENGTHS: { value: ConversationLength; label: string }[] = [
  { value: "standard", label: "Standard" },
  { value: "long", label: "Long" },
  { value: "longest", label: "Longest" },
];
const THINKING: { value: Thinking; label: string }[] = [
  { value: "off", label: "Off" },
  { value: "quick", label: "Quick" },
  { value: "deep", label: "Deep" },
];

/** 0.9.1: picture previews in chats; the same switch as "Pictures shown / hidden" in an open chat. Takes effect at once. */
export function PicturesCard() {
  const hidden = usePrefs((s) => s.hidePictures);
  const setHidden = usePrefs((s) => s.setHidePictures);
  return (
    <Card aria-label="Pictures" className="gap-2">
      <h2 className="m-0 text-base font-semibold text-stone-50">Pictures</h2>
      <SwitchRow first title="Show picture previews" description="Turn off to blur pictures in chats until you choose to see one." checked={!hidden} onChange={(on) => setHidden(!on)} />
    </Card>
  );
}

/** Sites whose links open without the "Open this page in your browser?" question (P28). */
export function LinksCard() {
  const [sites, setSites] = useState<string[]>(() => getTrustedSites());
  useEffect(() => {
    let alive = true;
    void loadTrustedSites().then((all) => alive && setSites(all)).catch(() => undefined);
    return () => {
      alive = false;
    };
  }, []);
  return (
    <Card aria-label="Links" className="gap-2">
      <h2 className="m-0 text-base font-semibold text-stone-50">Links</h2>
      <p className="m-0 text-text-secondary">Onyx Studio asks before it opens a web page in your browser. You can switch the question off for a site you trust.</p>
      {sites.length > 0 ? (
        <>
          <p className="m-0 text-stone-200">Opens without asking: {sites.join(", ")}</p>
          <div>
            <Button
              variant="ghost"
              onClick={() => {
                void clearTrustedSites().catch(() => undefined);
                setSites([]);
              }}
            >
              Ask me again for every site
            </Button>
          </div>
        </>
      ) : (
        <p className="m-0 text-stone-200">Every site asks first.</p>
      )}
    </Card>
  );
}

export function GeneralTab() {
  const qc = useQueryClient();
  const saved = useQuery({ queryKey: ["settings"], queryFn: getSettings });
  const status = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus });
  const advice = useQuery({ queryKey: ["memory-advice"], queryFn: getMemoryAdvice });
  const config = useQuery({ queryKey: ["basalt-config"], queryFn: () => getBasaltConfig() });
  const directory = useModelDirectory();

  const [draft, setDraft] = useState<Settings | null>(null);
  const [view, setView] = useState<"simple" | "advanced">("simple");
  const [showConfig, setShowConfig] = useState(false);
  const [showDetails, setShowDetails] = useState(false);
  const [error, setError] = useState<ShownError | null>(null);
  const [justSaved, setJustSaved] = useState(false);
  const [naming, setNaming] = useState(false);
  const [presetName, setPresetName] = useState("");
  const [undo, setUndo] = useState<{ preset: Settings["presets"][number]; index: number } | null>(null);
  const undoTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  // Start editing from what was saved; keep the draft if the person has already changed something.
  useEffect(() => {
    if (saved.data && draft === null) setDraft(saved.data);
  }, [saved.data, draft]);

  const current = draft ?? saved.data;
  const preview = useQuery({
    queryKey: ["preview-settings", JSON.stringify(current?.simple), JSON.stringify(current?.advanced)],
    queryFn: () => previewSettings(current as Settings),
    enabled: current !== undefined,
    staleTime: 30_000,
  });

  const running = status.data?.state === "running" || status.data?.state === "asleep";
  const dirty = saved.data && current ? isDirty(saved.data, current) : false;
  const rail = preview.data ? GUARD_RAILS[preview.data.badge] : null;

  const save = useMutation({
    mutationFn: async () => {
      if (!current) return;
      await saveSettings(current);
      if (running) {
        await stopServer();
        await startServer();
      }
    },
    onSuccess: async () => {
      setError(null);
      setJustSaved(true);
      await Promise.all([
        qc.invalidateQueries({ queryKey: ["settings"] }),
        qc.invalidateQueries({ queryKey: ["basalt-config"] }),
        qc.invalidateQueries({ queryKey: ["server-status"] }),
      ]);
    },
    onError: (e) => setError(toShownError(e)),
  });

  const update = (next: Settings) => {
    setDraft(next);
    setJustSaved(false);
  };

  // Presets are saved on their own, at once (no restart): only the preset list changes, never the unsaved edits.
  const savePresets = useMutation({
    mutationFn: async (next: Settings["presets"]) => {
      const base = (await qc.fetchQuery({ queryKey: ["settings"], queryFn: getSettings, staleTime: 0 })) as Settings;
      await saveSettings({ ...base, presets: next });
      return next;
    },
    onSuccess: async (next) => {
      setDraft((d) => (d ? { ...d, presets: next } : d));
      await qc.invalidateQueries({ queryKey: ["settings"] });
    },
    onError: (e) => setError(toShownError(e)),
  });

  useEffect(() => () => {
    if (undoTimer.current) clearTimeout(undoTimer.current);
  }, []);

  const nameProblem = current ? presetNameError(presetName, current.presets) : null;

  function createPreset() {
    if (!current || nameProblem) return;
    const next = addUserPreset(current, presetName);
    setNaming(false);
    setPresetName("");
    savePresets.mutate(next.presets);
  }

  function deletePreset(name: string) {
    if (!current) return;
    const index = current.presets.findIndex((p) => p.name === name);
    if (index < 0) return;
    setUndo({ preset: current.presets[index], index });
    if (undoTimer.current) clearTimeout(undoTimer.current);
    undoTimer.current = setTimeout(() => setUndo(null), 5000);
    savePresets.mutate(removeUserPreset(current, name).presets);
  }

  function undoDelete() {
    if (!current || !undo) return;
    if (undoTimer.current) clearTimeout(undoTimer.current);
    savePresets.mutate(restoreUserPreset(current, undo.preset, undo.index).presets);
    setUndo(null);
  }

  const modelName = directory.describe(localModel(status.data?.model ?? "")).name;
  const userPresets = useMemo(() => current?.presets ?? [], [current?.presets]);

  if (saved.error) {
    return <ErrorState message={toShownError(saved.error).message} details={toShownError(saved.error).details} fixLabel="Try again" onFix={() => void saved.refetch()} />;
  }
  if (!current) return <p className="m-0 text-text-secondary" aria-busy="true">Loading your settings…</p>;

  // Short on free memory and nothing chosen by hand: the cautious values are in use, so they are what the card shows.
  const cautious = advice.data?.applied === true && !current.simpleByHand;
  const shown = cautious ? { ...current.simple, conversationLength: "standard" as const, saveMemory: true } : current.simple;
  // Any change made here is the person's own choice from then on.
  const setSimple = (patch: Partial<Settings["simple"]>) => update({ ...current, simpleByHand: true, simple: { ...shown, ...patch } });

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="m-0 text-[13px] text-text-secondary">Model settings for {modelName} on this PC</p>
        <div role="group" aria-label="Settings view" className="inline-flex gap-0.5 rounded-[9px] border border-stone-800 bg-stone-950 p-[3px]">
          {(["simple", "advanced"] as const).map((v) => (
            <button
              key={v}
              type="button"
              aria-pressed={view === v}
              onClick={() => setView(v)}
              className={cx("min-h-7 cursor-pointer rounded-[7px] border-0 px-3 text-xs", view === v ? "bg-ember-500 font-semibold text-stone-950" : "bg-transparent text-stone-200 hover:bg-stone-850")}
            >
              {v === "simple" ? "Simple" : "Advanced"}
            </button>
          ))}
        </div>
      </div>

      <div className="flex flex-col gap-3">
        <section aria-label="Model settings" className="min-w-0 overflow-hidden rounded-xl border border-stone-800 bg-stone-900">
          {view === "simple" ? (
            <div className="flex flex-col gap-3 px-4 py-3">
              {advice.data ? (
                <Note tone="warn">{advice.data.message}</Note>
              ) : null}
              <SettingRow first title="Conversation length" description="How much of a chat or document the AI can remember at once." control={<Choice label="Conversation length" value={shown.conversationLength} options={LENGTHS} onChange={(v) => setSimple({ conversationLength: v })} />} />
              <SettingRow title="Thinking" description="How hard the model thinks before it answers. Deeper is slower." control={<Choice label="Thinking" value={shown.thinking} options={THINKING} onChange={(v) => setSimple({ thinking: v })} />} />
              <SwitchRow title="Save memory" description="Stores the conversation more compactly. Helps on tighter PCs." checked={shown.saveMemory} onChange={(v) => setSimple({ saveMemory: v })} />
            </div>
          ) : (
            <div>
              {ADVANCED_ROWS.map((row) => {
                const shown = showRow(row, current.advanced, config.data);
                return (
                  <div key={row.key} className="flex flex-wrap items-center gap-4 border-b border-stone-850 px-5 py-3.5">
                    <div className="flex min-w-[220px] flex-[1_1_260px] flex-col gap-0.5">
                      <span className="font-semibold text-stone-50">{row.name}</span>
                      <span className="leading-snug text-text-secondary">{row.help}</span>
                    </div>
                    <div className="w-[220px] max-w-full">
                      <Select
                        label={row.name}
                        hideLabel
                        value={shown.selected < 0 ? "" : String(shown.selected)}
                        className={shown.changed ? "border-ember-500" : undefined}
                        options={[...(shown.selected < 0 ? [{ value: "", label: "Automatic" }] : []), ...shown.options.map((o, i) => ({ value: String(i), label: o.label }))]}
                        onChange={(v) => v !== "" && update(withOverride(current, row.key, shown.options[Number(v)].value))}
                      />
                    </div>
                    <span className="flex w-[120px] items-center text-xs">
                      {shown.changed ? (
                        <button type="button" aria-label={`Reset ${row.name} to recommended`} onClick={() => update(withOverride(current, row.key, null, true))} className="cursor-pointer border-0 bg-transparent p-0 text-ember-400">
                          Changed · Reset
                        </button>
                      ) : (
                        <span className="text-text-secondary">Recommended</span>
                      )}
                    </span>
                  </div>
                );
              })}
              <BasaltUpdateAdvanced />
              {getTransportMode() === "local" && !isMobile() ? <MoreSpeed settings={current} onChange={update} /> : null}
              {getTransportMode() === "local" && !isMobile() ? <KeepReady /> : null}
              <AnswerFormatRow />
              <ReadAloudRow />
              <SpeechModelRow />
              {getTransportMode() === "local" && !isMobile() ? <ServerModeAdvanced /> : null}
              <div className="flex flex-wrap items-center gap-4 border-b border-stone-850 px-5 py-3.5">
                <div className="flex min-w-[220px] flex-[1_1_260px] flex-col gap-0.5">
                  <span className="font-semibold text-stone-50">Sharing on your network</span>
                  <span className="leading-snug text-text-secondary">Let paired devices use this PC. Change it under Devices.</span>
                </div>
                <span className="w-[220px] text-stone-200">Paired devices only</span>
                <span className="w-[120px] text-xs text-text-secondary">Set in Devices</span>
              </div>
              <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5">
                <button type="button" aria-expanded={showConfig} onClick={() => setShowConfig(!showConfig)} className="min-h-10 cursor-pointer border-0 bg-transparent p-0 text-ember-400">
                  {showConfig ? "Hide the Basalt config" : "Show the Basalt config"}
                </button>
                <span className="flex flex-wrap items-center gap-2 text-text-secondary">
                  Presets:
                  {BUILT_IN_PRESETS.map((p) => (
                    <button key={p.name} type="button" onClick={() => update(applyPreset(current, p))} className="min-h-8 cursor-pointer rounded-md border border-stone-700 bg-transparent px-2.5 text-[13px] text-stone-200 hover:bg-stone-850">
                      {p.name}
                    </button>
                  ))}
                  {userPresets.map((p) => (
                    <span key={p.name} className="inline-flex items-center rounded-md border border-stone-700">
                      <button type="button" onClick={() => update(applyPreset(current, { name: p.name, simple: p.simple, advanced: p.advanced }))} className="min-h-8 cursor-pointer rounded-l-md border-0 bg-transparent px-2.5 text-[13px] text-stone-200 hover:bg-stone-850">
                        {p.name}
                      </button>
                      <button type="button" aria-label={`Delete preset ${p.name}`} onClick={() => deletePreset(p.name)} className="min-h-8 min-w-8 cursor-pointer rounded-r-md border-0 border-l border-stone-700 bg-transparent text-[13px] text-text-secondary hover:bg-stone-850">
                        ×
                      </button>
                    </span>
                  ))}
                  <button type="button" onClick={() => setNaming(true)} className="min-h-8 cursor-pointer rounded-md border border-dashed border-stone-700 bg-transparent px-2.5 text-[13px] text-ember-400 hover:bg-stone-850">
                    Save as preset…
                  </button>
                </span>
              </div>
              {showConfig ? (
                <pre aria-label="Basalt config" className="m-0 max-h-80 overflow-auto border-t border-stone-850 bg-stone-950 p-4 text-xs text-stone-200">
                  {config.data ? JSON.stringify(config.data, null, 2) : "Basalt's config is written when the AI starts."}
                </pre>
              ) : null}
            </div>
          )}
          {/* The check, in one compact row: what it found, then the two buttons. */}
          {preview.error ? (
            <div className="border-t border-stone-850 p-3">
              <ErrorState message={toShownError(preview.error).message} details={toShownError(preview.error).details} fixLabel="Check again" onFix={() => void preview.refetch()} />
            </div>
          ) : rail && preview.data ? (
            <div aria-label="Memory check" className="flex flex-col gap-2 border-t border-stone-850 px-4 py-3 text-[13px]">
              <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
                <span aria-hidden="true" className={cx("size-2 shrink-0 rounded-full", GUARD_DOT[rail.tone])} />
                <span className="min-w-0 flex-1 basis-60 text-stone-200">
                  <span className="text-text-secondary">Checked against this PC: </span>
                  <span className={cx("font-medium", GUARD_TEXT[rail.tone])}>{rail.title}</span>
                  {Object.keys(preview.data.largestContext).length > 0 || preview.data.why ? (
                    <>
                      {" "}
                      <button type="button" aria-expanded={showDetails} onClick={() => setShowDetails(!showDetails)} className="cursor-pointer border-0 bg-transparent p-0 text-xs text-text-secondary underline">
                        {showDetails ? "Hide details" : "Show details"}
                      </button>
                    </>
                  ) : null}
                </span>
                <Button variant="ghost" size="sm" aria-label="Use recommended settings" onClick={() => update(applyPreset(current, BUILT_IN_PRESETS[0]))}>
                  Use recommended
                </Button>
                <Button variant="primary" size="sm" aria-label={save.isPending ? "Saving…" : running ? "Save and restart the model" : "Save settings"} disabled={!dirty || save.isPending || !rail.canSave} onClick={() => save.mutate()}>
                  {save.isPending ? "Saving…" : running ? "Save and restart" : "Save"}
                </Button>
              </div>
              {showDetails ? (
                <div className="flex flex-col gap-1 text-xs text-text-secondary">
                  <p className="m-0 leading-relaxed">{preview.data.why}</p>
                  <ul className="m-0 list-none p-0">
                    {contextLines(preview.data.largestContext).map((l) => (
                      <li key={l}>{l}</li>
                    ))}
                  </ul>
                </div>
              ) : null}
              {view === "advanced" && preview.data.split ? <MemorySplitBar split={preview.data.split} /> : null}
              {!rail.canSave ? <p className="m-0 text-error">Pick a shorter conversation length or turn on Save memory to continue.</p> : null}
              {justSaved && !dirty ? <p role="status" className="m-0 text-ok">Saved.</p> : null}
            </div>
          ) : (
            <div aria-busy="true" className="border-t border-stone-850 px-4 py-3 text-[13px] text-text-secondary">
              Checking these settings against this PC…
            </div>
          )}
        </section>
        {error ? <ErrorState message={error.message} details={error.details} fixLabel="Try again" onFix={() => save.mutate()} /> : null}
      </div>
      <PicturesCard />
      <LinksCard />
      <UpdatesCard />
      <Dialog
        open={naming}
        onClose={() => setNaming(false)}
        title="Save as preset"
        description="Stores the settings you have now under a name, so you can come back to them later."
        footer={
          <>
            <Button variant="ghost" onClick={() => setNaming(false)}>
              Cancel
            </Button>
            <Button variant="primary" onClick={createPreset} disabled={nameProblem !== null}>
              Save preset
            </Button>
          </>
        }
      >
        <form
          className="flex flex-col gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            createPreset();
          }}
        >
          <label htmlFor="preset-name" className="text-[13px] text-text-secondary">
            Preset name
          </label>
          <input id="preset-name" value={presetName} onChange={(e) => setPresetName(e.target.value)} placeholder="For example: Night mode" className={inputClass} />
          {presetName.trim() !== "" && nameProblem ? <p className="m-0 text-[13px] text-ember-300">{nameProblem}</p> : null}
        </form>
      </Dialog>
      {undo ? (
        <div role="status" className="fixed bottom-6 left-1/2 z-50 flex -translate-x-1/2 items-center gap-4 rounded-lg border border-stone-700 bg-stone-900 px-4 py-3 text-stone-50 shadow-lg">
          <span>Deleted preset “{undo.preset.name}”.</span>
          <button type="button" onClick={undoDelete} className="min-h-8 cursor-pointer border-0 bg-transparent p-0 font-semibold text-ember-400">
            Undo
          </button>
        </div>
      ) : null}
    </div>
  );
}
