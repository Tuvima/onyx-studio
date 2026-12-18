import { useQuery } from "@tanstack/react-query";
import { getMoreSpeedInfo, getRouter, previewGpuModes, previewMaxRunning } from "../../lib/api";
import type { GpuModeId, Settings } from "../../lib/api";
import { Select, Switch, cx } from "../../components";
import { withOverride } from "./advanced";

const row = "flex flex-wrap items-center gap-4 border-b border-stone-850 px-5 py-3.5";
const text = "flex min-w-[220px] flex-[1_1_260px] flex-col gap-0.5";

/** The settings this row writes, as the draft's overrides (Basalt's own names). */
export function chosenCards(settings: Settings): { gpu: string; mode: string } {
  const gpu = settings.advanced["gpu"];
  const mode = settings.advanced["gpu-mode"];
  return { gpu: typeof gpu === "string" && gpu.includes(",") ? gpu : "", mode: typeof mode === "string" ? mode : "" };
}

/** Switches "Use all graphics cards" on with Basalt's recommended mode, or off (one card). */
export function withAllCards(settings: Settings, on: boolean, gpu: string, mode: GpuModeId | ""): Settings {
  if (!on) return withOverride(withOverride(settings, "gpu", null, true), "gpu-mode", null, true);
  return withOverride(withOverride(settings, "gpu", gpu), "gpu-mode", mode);
}

/** One request at a time is Basalt's default, so 1 is "not set". */
export function withRequests(settings: Settings, n: number): Settings {
  return n <= 1 ? withOverride(settings, "max-running", null, true) : withOverride(settings, "max-running", Math.min(8, n));
}

export function requestsOf(settings: Settings): number {
  const v = settings.advanced["max-running"];
  return typeof v === "number" ? Math.min(8, Math.max(1, v)) : 1;
}

/** Settings › Advanced › "Use all graphics cards" (2+ RTX 50-series cards) and "Answer several requests at once". */
export function MoreSpeed({ settings, onChange }: { settings: Settings; onChange: (s: Settings) => void }) {
  const router = useQuery({ queryKey: ["router"], queryFn: getRouter });
  const routerOn = router.data?.enabled === true;
  const info = useQuery({ queryKey: ["more-speed-info"], queryFn: getMoreSpeedInfo, staleTime: 30_000 });
  const modes = useQuery({
    queryKey: ["gpu-modes", info.data?.gpus.gpu],
    queryFn: () => previewGpuModes(),
    enabled: info.data?.gpus.offer === true,
    staleTime: 60_000,
    retry: false,
  });
  const requests = requestsOf(settings);
  const cost = useQuery({
    queryKey: ["max-running", requests, JSON.stringify(settings.advanced["gpu-mode"] ?? null)],
    queryFn: () => previewMaxRunning(requests),
    staleTime: 30_000,
    retry: false,
  });
  const i = info.data;
  const { gpu: chosenGpu, mode } = chosenCards(settings);
  const recommended = modes.data?.find((m) => m.recommended);
  const on = chosenGpu !== "";
  const suggest = i?.suggestedRequests ?? 1;

  return (
    <>
      {i && i.gpus.cards.length > 1 ? (
        <div className={cx(row, "flex-col items-stretch")}>
          <div className="flex flex-wrap items-center gap-4">
            <div className={text}>
              <span className="font-semibold text-stone-50">Use all graphics cards</span>
              <span className="leading-snug text-text-secondary">
                This PC has {i.gpus.cards.length} NVIDIA cards: {i.gpus.cards.map((c) => `${c.name} (${Math.round(c.vramMib / 1024)} GB)`).join(", ")}.
              </span>
            </div>
            {i.gpus.offer ? (
              <Switch
                label="Use all graphics cards"
                checked={on}
                disabled={routerOn || (!on && !recommended)}
                onChange={(v) => onChange(withAllCards(settings, v, i.gpus.gpu, recommended?.mode ?? "peer"))}
              />
            ) : null}
          </div>
          {i.gpus.explanation ? <p className="m-0 text-text-secondary">{i.gpus.explanation}</p> : null}
          {routerOn ? <p className="m-0 text-text-secondary">Turn off “Keep more than one model ready” first: those models already use a card each.</p> : null}
          {i.gpus.offer && modes.isPending ? <p className="m-0 text-text-secondary" aria-busy="true">Checking each way of sharing the work…</p> : null}
          {i.gpus.offer && modes.data ? (
            <fieldset className="m-0 flex flex-col gap-2 border-0 p-0">
              <legend className="mb-1 p-0 text-text-secondary">How the cards work together. Each one was checked by Basalt&apos;s memory planner.</legend>
              {modes.data.map((m) => (
                <label key={m.mode} className={cx("flex items-start gap-2.5 rounded-lg bg-stone-950 p-3", !m.available && "opacity-70")}>
                  <input
                    type="radio"
                    name="gpu-mode"
                    className="mt-1"
                    disabled={!m.available || !on}
                    checked={on && (mode || recommended?.mode) === m.mode}
                    onChange={() => onChange(withAllCards(settings, true, i.gpus.gpu, m.mode))}
                  />
                  <span className="flex flex-col gap-0.5">
                    <span className="font-semibold text-stone-50">
                      {m.title}
                      {m.recommended ? <span className="ml-2 text-xs font-normal text-ember-400">Recommended</span> : null}
                    </span>
                    <span className="text-text-secondary">{m.plain}</span>
                    <span className="text-[13px] text-stone-200">{m.available ? (m.fit?.split?.sentence ?? m.fit?.why) : `Not possible: ${m.unavailableWhy}`}</span>
                  </span>
                </label>
              ))}
            </fieldset>
          ) : null}
        </div>
      ) : null}

      <div className={cx(row, "flex-col items-stretch")}>
        <div className="flex flex-wrap items-center gap-4">
          <div className={text}>
            <span className="font-semibold text-stone-50">Answer several requests at once</span>
            <span className="leading-snug text-text-secondary">
              Lets more than one chat, device or coding app get answers at the same time. One at a time is fastest for a single person.
              {suggest > 1 ? ` ${i?.pairedDevices ? "Devices are paired" : "A coding app is connected"}, so ${suggest} is suggested.` : ""}
            </span>
          </div>
          <div className="w-[220px] max-w-full">
            <Select
              label="Answer several requests at once"
              hideLabel
              value={String(requests)}
              options={Array.from({ length: 8 }, (_, k) => ({ value: String(k + 1), label: k === 0 ? "1 (one at a time)" : String(k + 1) }))}
              onChange={(v) => onChange(withRequests(settings, Number(v)))}
            />
          </div>
        </div>
        {cost.data ? (
          <p role="status" className={cx("m-0", cost.data.badge === "wont-run" ? "text-error" : "text-text-secondary")}>
            {cost.data.sentence}
          </p>
        ) : null}
        {suggest > 1 && requests === 1 ? (
          <div>
            <button type="button" onClick={() => onChange(withRequests(settings, suggest))} className="min-h-10 cursor-pointer border-0 bg-transparent p-0 text-ember-400">
              Use the suggested {suggest}
            </button>
          </div>
        ) : null}
      </div>
    </>
  );
}
