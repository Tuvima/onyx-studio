import { useEffect, useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getBasaltConfig, getServerStatus, getSettings, localModel, previewSettings, saveSettings, startServer, stopServer } from "../../lib/api";
import type { ConversationLength, Settings, Thinking } from "../../lib/api";
import { Button, Card, ErrorState, Select, cx, toShownError, useModelDirectory } from "../../components";
import type { ShownError } from "../../components";
import {
  ADVANCED_ROWS,
  BUILT_IN_PRESETS,
  GUARD_BORDER,
  GUARD_RAILS,
  GUARD_TEXT,
  applyPreset,
  contextLines,
  isDirty,
  showRow,
  withOverride,
} from "./advanced";
import { BasaltUpdateAdvanced } from "./BasaltUpdateAdvanced";
import { Choice, SwitchRow } from "./ui";
import { UpdatesCard } from "./UpdatesCard";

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

export function GeneralTab() {
  const qc = useQueryClient();
  const saved = useQuery({ queryKey: ["settings"], queryFn: getSettings });
  const status = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus });
  const config = useQuery({ queryKey: ["basalt-config"], queryFn: () => getBasaltConfig() });
  const directory = useModelDirectory();

  const [draft, setDraft] = useState<Settings | null>(null);
  const [view, setView] = useState<"simple" | "advanced">("simple");
  const [showConfig, setShowConfig] = useState(false);
  const [showDetails, setShowDetails] = useState(false);
  const [error, setError] = useState<ShownError | null>(null);
  const [justSaved, setJustSaved] = useState(false);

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

  const modelName = directory.describe(localModel(status.data?.model ?? "")).name;
  const presets = useMemo(() => [...BUILT_IN_PRESETS, ...(current?.presets ?? []).map((p) => ({ name: p.name, simple: p.simple, advanced: p.advanced }))], [current?.presets]);

  if (saved.error) {
    return <ErrorState message={toShownError(saved.error).message} details={toShownError(saved.error).details} fixLabel="Try again" onFix={() => void saved.refetch()} />;
  }
  if (!current) return <p className="m-0 text-text-secondary" aria-busy="true">Loading your settings…</p>;

  const setSimple = (patch: Partial<Settings["simple"]>) => update({ ...current, simple: { ...current.simple, ...patch } });

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <p className="m-0 text-text-secondary">Model settings for {modelName} on this PC</p>
        <div role="group" aria-label="Settings view" className="inline-flex rounded-[10px] border border-stone-850 bg-stone-900 p-1">
          {(["simple", "advanced"] as const).map((v) => (
            <button
              key={v}
              type="button"
              aria-pressed={view === v}
              onClick={() => setView(v)}
              className={cx("min-h-10 cursor-pointer rounded-[7px] border-0 px-[18px] font-semibold", view === v ? "bg-ember-500 text-stone-950" : "bg-transparent text-stone-200")}
            >
              {v === "simple" ? "Simple" : "Advanced"}
            </button>
          ))}
        </div>
      </div>

      <div className="flex flex-wrap items-start gap-5">
        <section className="min-w-0 flex-[999_1_480px] overflow-hidden rounded-xl border border-stone-850 bg-stone-900">
          {view === "simple" ? (
            <div className="flex flex-col gap-6 p-6">
              <div className="flex flex-col gap-2">
                <span className="font-semibold text-stone-50">Conversation length</span>
                <span className="text-text-secondary">How much of a chat or document the AI can remember at once.</span>
                <Choice label="Conversation length" value={current.simple.conversationLength} options={LENGTHS} onChange={(v) => setSimple({ conversationLength: v })} />
              </div>
              <div className="flex flex-col gap-2">
                <span className="font-semibold text-stone-50">Thinking</span>
                <span className="text-text-secondary">How hard the model thinks before it answers. Deeper is slower.</span>
                <Choice label="Thinking" value={current.simple.thinking} options={THINKING} onChange={(v) => setSimple({ thinking: v })} />
              </div>
              <SwitchRow first title="Save memory" description="Stores the conversation more compactly. Helps on tighter PCs." checked={current.simple.saveMemory} onChange={(v) => setSimple({ saveMemory: v })} />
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
                  {presets.map((p) => (
                    <button key={p.name} type="button" onClick={() => update(applyPreset(current, p))} className="min-h-8 cursor-pointer rounded-md border border-stone-700 bg-transparent px-2.5 text-[13px] text-stone-200 hover:bg-stone-850">
                      {p.name}
                    </button>
                  ))}
                </span>
              </div>
              {showConfig ? (
                <pre aria-label="Basalt config" className="m-0 max-h-80 overflow-auto border-t border-stone-850 bg-stone-950 p-4 text-xs text-stone-200">
                  {config.data ? JSON.stringify(config.data, null, 2) : "Basalt's config is written when the AI starts."}
                </pre>
              ) : null}
            </div>
          )}
        </section>

        <aside className="flex min-w-0 flex-[1_1_280px] flex-col gap-3.5">
          {preview.error ? (
            <ErrorState message={toShownError(preview.error).message} details={toShownError(preview.error).details} fixLabel="Check again" onFix={() => void preview.refetch()} />
          ) : rail && preview.data ? (
            <Card className={cx("gap-2.5 border", GUARD_BORDER[rail.tone])} aria-label="Memory check">
              <span className={cx("text-[13px] font-semibold", GUARD_TEXT[rail.tone])}>Checked against this PC</span>
              <h2 className="m-0 text-xl font-semibold text-stone-50">{rail.title}</h2>
              <p className="m-0 leading-relaxed">{preview.data.why}</p>
              {Object.keys(preview.data.largestContext).length > 0 ? (
                <>
                  <button type="button" aria-expanded={showDetails} onClick={() => setShowDetails(!showDetails)} className="cursor-pointer self-start border-0 bg-transparent p-0 text-[13px] text-text-secondary underline">
                    {showDetails ? "Hide details" : "Show details"}
                  </button>
                  {showDetails ? (
                    <ul className="m-0 list-none p-0 text-xs text-text-secondary">
                      {contextLines(preview.data.largestContext).map((l) => (
                        <li key={l}>{l}</li>
                      ))}
                    </ul>
                  ) : null}
                </>
              ) : null}
            </Card>
          ) : (
            <Card aria-busy="true">
              <span className="text-text-secondary">Checking these settings against this PC…</span>
            </Card>
          )}
          {error ? <ErrorState message={error.message} details={error.details} fixLabel="Try again" onFix={() => save.mutate()} /> : null}
          <Button variant="primary" size="lg" disabled={!dirty || save.isPending || (rail !== null && !rail.canSave)} onClick={() => save.mutate()}>
            {save.isPending ? "Saving…" : running ? "Save and restart the model" : "Save settings"}
          </Button>
          {rail && !rail.canSave ? <p className="m-0 text-[13px] text-error">Pick a shorter conversation length or turn on Save memory to continue.</p> : null}
          {justSaved && !dirty ? <p role="status" className="m-0 text-[13px] text-ok">Saved.</p> : null}
          <Button variant="ghost" size="lg" onClick={() => update(applyPreset(current, BUILT_IN_PRESETS[0]))}>
            Use recommended settings
          </Button>
        </aside>
      </div>
      <UpdatesCard />
    </div>
  );
}
