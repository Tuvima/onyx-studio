import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getAppInfo, getPowerSettings, listDevices, savePowerSettings } from "../../lib/api";
import type { Day, IdleMode, PowerSettings } from "../../lib/api";
import { Card, ErrorState, Select, cx, toShownError } from "../../components";
import { Note, SettingRow, SwitchRow } from "./ui";

const DAYS: { id: Day; letter: string; name: string }[] = [
  { id: "mon", letter: "M", name: "Monday" },
  { id: "tue", letter: "T", name: "Tuesday" },
  { id: "wed", letter: "W", name: "Wednesday" },
  { id: "thu", letter: "T", name: "Thursday" },
  { id: "fri", letter: "F", name: "Friday" },
  { id: "sat", letter: "S", name: "Saturday" },
  { id: "sun", letter: "S", name: "Sunday" },
];

const MODES: { id: IdleMode; title: string; badge?: string; note: string }[] = [
  { id: "always", title: "Always ready", note: "Answers instantly, but keeps the model's graphics memory and RAM busy all the time." },
  { id: "idle", title: "Free memory when idle", badge: "Recommended", note: "Gives everything back after a quiet spell. The next question wakes it up first." },
  { id: "while-open", title: "Only while Onyx Studio is open", note: "Closing the window stops the model. Your phone can only use it while the app is open." },
];

const IDLE_OPTIONS = [
  { value: "5", label: "5 minutes" },
  { value: "15", label: "15 minutes" },
  { value: "60", label: "1 hour" },
];

/** What waking up costs, by operating system and mode. */
export function wakeNote(mode: IdleMode, platform: string): string {
  if (mode === "always") return "Your conversations are saved either way. Nothing is lost when memory is freed.";
  if (mode === "while-open") return "Your conversations are saved, so reopening picks up where you left off.";
  const wake =
    platform === "linux"
      ? "On Linux it wakes in about 4 seconds."
      : "On Windows the first question after a rest can take up to about 40 seconds while the model loads; your phone shows \"Waking up your PC\".";
  return `${wake} Conversations are kept either way.`;
}

function osName(platform: string): string {
  return platform === "windows" ? "Windows" : platform === "macos" ? "macOS" : "your computer";
}

function formatTime(hhmm: string): string {
  const [h, m] = hhmm.split(":").map(Number);
  if (Number.isNaN(h)) return hhmm;
  return `${h % 12 === 0 ? 12 : h % 12}:${String(m).padStart(2, "0")} ${h < 12 ? "AM" : "PM"}`;
}

export function PowerTab() {
  const qc = useQueryClient();
  const power = useQuery({ queryKey: ["power-settings"], queryFn: getPowerSettings });
  const info = useQuery({ queryKey: ["app-info"], queryFn: getAppInfo, staleTime: Infinity });
  const devices = useQuery({ queryKey: ["devices"], queryFn: listDevices });

  // Every change is saved at once; the screen shows the new value straight away.
  const save = useMutation({
    mutationFn: (next: PowerSettings) => savePowerSettings(next),
    onMutate: (next) => {
      qc.setQueryData(["power-settings"], next);
    },
    onSettled: () => {
      void qc.invalidateQueries({ queryKey: ["power-settings"] });
      // Turning this on turns off "start at sign-in without a window".
      void qc.invalidateQueries({ queryKey: ["server-autostart"] });
    },
  });

  if (power.error) {
    return <ErrorState message={toShownError(power.error).message} details={toShownError(power.error).details} fixLabel="Try again" onFix={() => void power.refetch()} />;
  }
  const p = power.data;
  if (!p) return <p className="m-0 text-text-secondary" aria-busy="true">Loading…</p>;
  const platform = info.data?.platform ?? "windows";
  const os = osName(platform);
  const set = (patch: Partial<PowerSettings>) => save.mutate({ ...p, ...patch });
  const hours = p.deviceHours;
  const setHours = (patch: Partial<PowerSettings["deviceHours"]>) => set({ deviceHours: { ...hours, ...patch } });
  const phone = devices.data?.[0];

  return (
    <div className="flex flex-wrap items-start gap-5">
      {save.error ? (
        <div className="w-full">
          <ErrorState message={toShownError(save.error).message} details={toShownError(save.error).details} fixLabel="Try again" onFix={() => save.reset()} />
        </div>
      ) : null}
      <div className="flex min-w-0 flex-[999_1_480px] flex-col gap-5">
        <Card title="Starting up">
          <SwitchRow
            first
            title={`Start with ${os}`}
            description="Onyx Studio waits quietly in the system tray, so your phone can reach it any time. It doesn't load a model until someone asks something. Turning this on turns off “Start at sign-in without a window” in Settings > General > Advanced."
            checked={p.startWithOs}
            onChange={(v) => set({ startWithOs: v })}
          />
          <SwitchRow title="Open the window at start" description="Off keeps it in the tray only." checked={p.openWindowAtStart} onChange={(v) => set({ openWindowAtStart: v })} />
        </Card>

        <Card title="When nobody is using it" description="Choose how quickly the model gives back your graphics card and memory for games and other apps.">
          <div role="radiogroup" aria-label="Idle behaviour" className="flex flex-col gap-2.5">
            {MODES.map((m) => {
              const on = p.idleMode === m.id;
              return (
                <button
                  key={m.id}
                  type="button"
                  role="radio"
                  aria-checked={on}
                  onClick={() => set({ idleMode: m.id })}
                  className={cx("flex cursor-pointer items-start gap-3.5 rounded-[10px] border bg-stone-950 px-4 py-3.5 text-left text-inherit", on ? "border-ember-500" : "border-stone-800")}
                >
                  <span aria-hidden="true" className={cx("mt-0.5 flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-full border-2", on ? "border-ember-500" : "border-stone-800")}>
                    <span className={cx("h-2 w-2 rounded-full", on ? "bg-ember-500" : "bg-transparent")} />
                  </span>
                  <span className="flex flex-1 flex-col gap-0.5">
                    <span className="font-semibold text-stone-50">
                      {m.title}
                      {m.badge ? <span className="ml-2 text-xs font-semibold text-ember-400">{m.badge}</span> : null}
                    </span>
                    <span className="leading-snug text-text-secondary">{m.note}</span>
                  </span>
                </button>
              );
            })}
          </div>
          {p.idleMode === "idle" ? (
            <div className="flex flex-wrap items-center gap-3">
              <Select
                label="Free memory after"
                value={String(p.idleMinutes)}
                options={IDLE_OPTIONS.some((o) => o.value === String(p.idleMinutes)) ? IDLE_OPTIONS : [...IDLE_OPTIONS, { value: String(p.idleMinutes), label: `${p.idleMinutes} minutes` }]}
                onChange={(v) => set({ idleMinutes: Number(v) })}
              />
              <span className="mt-6 text-text-secondary">with no questions</span>
            </div>
          ) : null}
          <Note>{wakeNote(p.idleMode, platform)}</Note>
          <SwitchRow
            title="Free the graphics card when a game starts"
            description="Onyx Studio steps aside while a full-screen game runs, and comes back after."
            checked={p.freeGpuForGames}
            onChange={(v) => set({ freeGpuForGames: v })}
          />
        </Card>
      </div>

      <div className="flex min-w-0 flex-[1_1_300px] flex-col gap-5">
        <Card title="Hours for other devices">
          <p className="m-0 leading-normal">Your phone and other computers can use this PC's models during these hours. This PC can always use them.</p>
          <SwitchRow first title="Only during these hours" checked={hours.enabled} onChange={(v) => setHours({ enabled: v })} />
          <div className={cx("flex flex-col gap-3.5", !hours.enabled && "opacity-60")}>
            <div className="flex flex-wrap items-center gap-2.5">
              <label className="sr-only" htmlFor="hours-start">
                Start time, now {formatTime(hours.start)}
              </label>
              <input id="hours-start" type="time" value={hours.start} disabled={!hours.enabled} onChange={(e) => e.target.value && setHours({ start: e.target.value })} className="min-h-10 rounded-lg border border-stone-800 bg-stone-950 px-3 text-stone-50" />
              <span className="text-text-secondary">to</span>
              <label className="sr-only" htmlFor="hours-end">
                End time, now {formatTime(hours.end)}
              </label>
              <input id="hours-end" type="time" value={hours.end} disabled={!hours.enabled} onChange={(e) => e.target.value && setHours({ end: e.target.value })} className="min-h-10 rounded-lg border border-stone-800 bg-stone-950 px-3 text-stone-50" />
            </div>
            <div role="group" aria-label="Days" className="flex flex-wrap gap-1.5">
              {DAYS.map((d) => {
                const on = hours.days.includes(d.id);
                return (
                  <button
                    key={d.id}
                    type="button"
                    aria-pressed={on}
                    aria-label={d.name}
                    disabled={!hours.enabled}
                    onClick={() => setHours({ days: on ? hours.days.filter((x) => x !== d.id) : [...hours.days, d.id] })}
                    className={cx("h-9 w-9 cursor-pointer rounded-full border text-[13px] font-semibold disabled:cursor-not-allowed", on ? "border-ember-500 bg-ember-500 text-stone-950" : "border-stone-700 bg-transparent text-stone-200")}
                  >
                    {d.letter}
                  </button>
                );
              })}
            </div>
          </div>
          <span className="text-[13px] text-text-secondary">Outside these hours, your phone shows "Your PC is off for the night" and offers a cloud model if you've added one.</span>
        </Card>

        <Card title="Your phone">
          <span className={cx("flex items-center gap-2 font-semibold", phone ? "text-ok" : "text-text-secondary")}>
            <span aria-hidden="true" className={cx("h-2 w-2 rounded-full", phone ? "bg-ok" : "bg-stone-500")} />
            {phone ? `${phone.name} · paired` : "No phone paired yet"}
          </span>
          <SwitchRow
            first
            title="Keep this PC awake while sharing"
            description={`${os === "Windows" ? "Windows sleep" : "Sleep"} would cut your phone off. Off lets the PC sleep as usual.`}
            checked={p.keepAwakeWhileSharing}
            onChange={(v) => set({ keepAwakeWhileSharing: v })}
          />
          <SettingRow
            title="Reach it away from home"
            description="Uses a private encrypted link, so nothing is opened to the internet. Coming after the phone app."
            control={<span className="inline-block h-6 w-11 shrink-0 rounded-full bg-stone-800 opacity-60" role="img" aria-label="Off, coming soon" />}
          />
        </Card>
      </div>
    </div>
  );
}
