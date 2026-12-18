import { useEffect, useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { getLocations, getPowerSettings, getHardwareReport, listDrives, recommend, savePowerSettings } from "../../lib/api";
import type { DriveInfo } from "../../lib/api";
import { Button, ErrorState, Progress, Switch, cx, formatBytes, toShownError, Dialog } from "../../components";
import { SetupShell, Title, type StepProps } from "./SetupShell";
import {
  DRIVE_KIND,
  DRIVE_SPEED,
  bestDrive,
  driveName,
  driveNote,
  modelsFolderOn,
  pickFolder,
  setLocations,
  type Locations,
} from "./setupApi";

const TONE = { ok: "bg-ok text-ok", warn: "bg-ember-300 text-ember-300", error: "bg-error text-error" } as const;

function PlaceCard({
  title,
  note,
  need,
  path,
  msg,
  tone,
  highlight,
  onChange,
}: {
  title: string;
  note: string;
  need: string;
  path: string;
  msg: string;
  tone: keyof typeof TONE;
  highlight?: boolean;
  /** Absent for a location that can't be changed here (the app folder). */
  onChange?: () => void;
}) {
  return (
    <section className={cx("flex flex-col gap-3 rounded-xl border bg-stone-900 px-5 py-[18px]", highlight ? "border-ember-500" : "border-stone-850")}>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-0 flex-col gap-1">
          <h2 className="m-0 text-base font-semibold text-stone-50">{title}</h2>
          <span className="leading-snug text-text-secondary">{note}</span>
        </div>
        <span className="whitespace-nowrap rounded-full bg-stone-850 px-2.5 py-1 text-xs">Needs {need}</span>
      </div>
      <div className="flex flex-wrap items-center gap-2.5">
        <span className="flex min-h-[42px] min-w-0 flex-[1_1_280px] items-center overflow-hidden text-ellipsis whitespace-nowrap rounded-lg border border-stone-800 bg-stone-950 px-3.5 text-stone-50" title={path}>
          {path}
        </span>
        {onChange ? (
          <Button variant="ghost" size="lg" aria-label={`Change ${title} location`} onClick={onChange}>
            Change
          </Button>
        ) : null}
      </div>
      <span className={cx("flex items-center gap-2 text-[13px]", TONE[tone].split(" ")[1])}>
        <span aria-hidden="true" className={cx("h-2 w-2 rounded-full", TONE[tone].split(" ")[0])} />
        {msg}
      </span>
    </section>
  );
}

/** Step 3: where Onyx Studio, Basalt and the models go, plus Start with Windows. */
export function LocationsStep({ state, save, go }: StepProps) {
  const drives = useQuery({ queryKey: ["drives"], queryFn: listDrives });
  const report = useQuery({ queryKey: ["hardware-report"], queryFn: () => getHardwareReport() });
  const defaults = useQuery({ queryKey: ["locations"], queryFn: getLocations });
  const power = useQuery({ queryKey: ["power-settings"], queryFn: getPowerSettings });
  const rec = useQuery({ queryKey: ["recommend", ["chat"]], queryFn: () => recommend(["chat"]) });

  const family = report.data?.os.family ?? "windows";
  const osName = family === "windows" ? "Windows" : family === "macos" ? "your Mac" : "your computer";
  const modelBytes = rec.data?.[0]?.pack.totalSize ?? 0;

  const list = useMemo(() => drives.data ?? [], [drives.data]);
  const best = useMemo(() => bestDrive(list), [list]);
  const [drive, setDrive] = useState<string | null>(state.drive);
  const [paths, setPaths] = useState<Locations | null>(state.locations);
  const [startWithOs, setStartWithOs] = useState(state.startWithOs);
  const [editing, setEditing] = useState<keyof Locations | null>(null);
  const [typed, setTyped] = useState("");
  const [fail, setFail] = useState<ReturnType<typeof toShownError> | null>(null);

  // Fill in defaults once the drives and install info are known.
  useEffect(() => {
    if (!drives.data || !report.data || !defaults.data) return;
    const chosen = drive ?? best?.mount ?? null;
    if (drive === null && chosen) setDrive(chosen);
    if (paths === null) {
      const base = defaults.data;
      const d = list.find((x) => x.mount === chosen);
      setPaths({ app: base.app, basalt: base.basalt, models: d ? modelsFolderOn(d) : base.models });
    }
  }, [drives.data, report.data, defaults.data, drive, paths, best, list]);

  const chosenDrive: DriveInfo | undefined = list.find((d) => d.mount === drive);
  const note = chosenDrive ? driveNote(chosenDrive, modelBytes) : { tone: "ok" as const, text: "Models are stored in this folder." };

  function pickDrive(d: DriveInfo) {
    setDrive(d.mount);
    setPaths((p) => (p ? { ...p, models: modelsFolderOn(d) } : p));
  }

  async function change(which: keyof Locations) {
    const picked = await pickFolder(paths?.[which] ?? "");
    if (picked) apply(which, picked);
    else {
      setTyped(paths?.[which] ?? "");
      setEditing(which);
    }
  }

  function apply(which: keyof Locations, path: string) {
    setPaths((p) => (p ? { ...p, [which]: path } : p));
    if (which === "models") {
      const match = list.find((d) => path.toLowerCase().startsWith(d.mount.toLowerCase()));
      if (match) setDrive(match.mount);
    }
  }

  async function next() {
    if (!paths) return;
    try {
      await setLocations(paths);
      if (power.data) await savePowerSettings({ ...power.data, startWithOs });
      await save({ step: 4, locations: paths, drive, startWithOs });
      go(4);
    } catch (e) {
      setFail(toShownError(e));
    }
  }

  const loading = drives.isLoading || report.isLoading || defaults.isLoading;
  const blocked = note.tone === "error";
  const modelNeed = modelBytes ? `${formatBytes(modelBytes)} for your first model` : "room for your first model";
  const places: { key: keyof Locations; title: string; note: string; need: string; msg: string; tone: keyof typeof TONE }[] = [
    { key: "app", title: "Onyx Studio", note: "The app, your settings and your chats. Set when Onyx Studio was installed.", need: "0.2 GB", msg: "Installed for you only, so no admin password needed", tone: "ok" },
    {
      key: "basalt",
      title: "Basalt engine",
      note: "The part that runs models, plus its helpers. Kept separate so it can update on its own.",
      need: "3 GB",
      msg: "Same drive as the app is fine; it barely affects speed",
      tone: "ok",
    },
    {
      key: "models",
      title: "Models",
      note: "The big files. Speed matters here: some of each model is read from the drive while it answers.",
      need: modelNeed,
      msg: note.text,
      tone: note.tone,
    },
  ];

  return (
    <SetupShell step={3}>
      <section className="flex min-w-0 flex-[999_1_600px] flex-col gap-5">
        <Title sub="We've picked the best spots on this PC. Models are big and load faster from a fast drive, so they get their own choice.">Where should things go?</Title>
        {loading ? <Progress label="Looking at your drives" /> : null}
        {drives.isError ? <ErrorState message={toShownError(drives.error).message} fixLabel="Try again" onFix={() => void drives.refetch()} /> : null}
        {paths
          ? places.map((p) => (
              <PlaceCard key={p.key} title={p.title} note={p.note} need={p.need} path={paths[p.key]} msg={p.msg} tone={p.tone} highlight={p.key === "models"} onChange={p.key === "app" ? undefined : () => void change(p.key)} />
            ))
          : null}
        <div className="flex flex-col gap-3.5 rounded-xl border border-stone-850 bg-stone-900 px-5 py-[18px]">
          <div className="flex items-center gap-4">
            <span className="flex flex-1 flex-col gap-1">
              <span id="start-label" className="text-base font-semibold text-stone-50">
                Start Onyx Studio with {osName === "Windows" ? "Windows" : "your computer"}
              </span>
              <span className="leading-snug text-text-secondary">Recommended if you&apos;ll use it from your phone. It waits in the system tray and only loads a model when you ask something.</span>
            </span>
            <Switch checked={startWithOs} onChange={setStartWithOs} label={`Start Onyx Studio with ${osName === "Windows" ? "Windows" : "your computer"}`} />
          </div>
          <span className="text-[13px] text-text-secondary">
            When nobody&apos;s using it, it frees your graphics card after {power.data?.idleMinutes ?? 15} minutes. Change this later in Settings, under When it runs.
          </span>
        </div>
        {fail ? <ErrorState message={fail.message} details={fail.details} fixLabel={fail.fix ?? "Try again"} onFix={() => void next()} /> : null}
      </section>
      <aside className="flex min-w-0 flex-[1_1_320px] flex-col gap-3">
        <span className="text-[13px] font-semibold text-text-secondary">Drives on this PC</span>
        <p className="m-0 text-[13px] text-text-secondary">Pick a drive for your models:</p>
        {!loading && list.length === 0 ? <p className="m-0 text-text-secondary">No drives found. Use Change to type a folder for your models.</p> : null}
        <div role="radiogroup" aria-label="Drive for models" className="flex flex-col gap-2.5">
          {list.map((d) => {
            const on = d.mount === drive;
            const used = d.totalBytes > 0 ? Math.round(((d.totalBytes - d.freeBytes) / d.totalBytes) * 100) : 0;
            return (
              <button
                key={d.mount}
                type="button"
                role="radio"
                aria-checked={on}
                onClick={() => pickDrive(d)}
                className={cx("flex w-full cursor-pointer flex-col gap-2 rounded-xl border bg-stone-900 px-4 py-3.5 text-left text-inherit", on ? "border-ember-500" : "border-stone-850")}
              >
                <span className="flex w-full items-center justify-between gap-2">
                  <span className="font-semibold text-stone-50">{driveName(d)}</span>
                  <span className={cx("text-xs font-semibold", d.speed === "slow" ? "text-ember-300" : d.speed === "unknown" ? "text-text-secondary" : "text-ok")}>{DRIVE_SPEED[d.speed]}</span>
                </span>
                <span className="block h-1.5 w-full overflow-hidden rounded-full bg-stone-800">
                  <span className="block h-full bg-stone-500" style={{ width: `${used}%` }} />
                </span>
                <span className="text-xs text-text-secondary">
                  {formatBytes(d.freeBytes)} free of {formatBytes(d.totalBytes)} · {DRIVE_KIND[d.kind]}
                </span>
              </button>
            );
          })}
        </div>
        <div className="mt-auto flex justify-end gap-2.5 pt-3">
          <Button variant="ghost" size="lg" onClick={() => go(2)}>
            Back
          </Button>
          <Button variant="primary" size="lg" disabled={!paths || blocked} onClick={() => void next()}>
            Continue
          </Button>
        </div>
      </aside>
      <Dialog
        open={editing !== null}
        onClose={() => setEditing(null)}
        title="Choose a folder"
        description="Type the folder you'd like to use. Onyx Studio creates it if it doesn't exist."
        footer={
          <>
            <Button variant="ghost" onClick={() => setEditing(null)}>
              Cancel
            </Button>
            <Button
              variant="primary"
              disabled={!typed.trim()}
              onClick={() => {
                if (editing) apply(editing, typed.trim());
                setEditing(null);
              }}
            >
              Use this folder
            </Button>
          </>
        }
      >
        <label className="flex flex-col gap-1.5">
          <span className="text-text-secondary">Folder</span>
          <input
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
            className="min-h-10 rounded-lg border border-stone-700 bg-stone-950 px-3 text-stone-50"
          />
        </label>
      </Dialog>
    </SetupShell>
  );
}
