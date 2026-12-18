import { useEffect, useState } from "react";
import { Link } from "react-router";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertCircle, CheckCircle2 } from "lucide-react";
import { addModelLink, clearHfToken, hasHfToken, getAppInfo, getLocations, getSources, inspectLink, listDrives, listLocalModels, setHfToken, setSources } from "../../lib/api";
import type { LinkInspection, Sources } from "../../lib/api";
import { Button, Card, ErrorState, formatBytes, toShownError } from "../../components";
import type { ShownError } from "../../components";
import { MoveModelsDialog } from "./MoveModelsDialog";
import { Note, SwitchRow, inputClass } from "./ui";

const STORE_NAMES: Record<string, string> = { windows: "Windows Credential Manager", macos: "the macOS Keychain" };

const SOURCE_ROWS: { key: keyof Sources; title: string; text: string }[] = [
  { key: "onyxPicks", title: "Onyx Studio picks", text: "A short list the Onyx Studio team tests and recommends by graphics card size. Updated without an app update." },
  { key: "basaltOfficial", title: "Basalt's official list", text: "Every model the Basalt project publishes, from the list shipped with Basalt." },
  { key: "community", title: "Hugging Face community", text: "Other people's Basalt files found by searching Hugging Face. Marked Community, and not checked by us." },
];

export function SourcesTab() {
  return (
    <div className="flex flex-wrap items-start gap-5">
      <div className="flex min-w-0 flex-[999_1_480px] flex-col gap-5">
        <AddFromLink />
        <SourceSwitches />
      </div>
      <div className="flex min-w-0 flex-[1_1_300px] flex-col gap-5">
        <HuggingFaceCard />
        <ModelFolderCard />
      </div>
    </div>
  );
}

function AddFromLink() {
  const qc = useQueryClient();
  const local = useQuery({ queryKey: ["local-models"], queryFn: listLocalModels });
  const [url, setUrl] = useState("");
  const [result, setResult] = useState<LinkInspection | null>(null);
  const [added, setAdded] = useState(false);
  const [error, setError] = useState<ShownError | null>(null);

  const check = useMutation({
    mutationFn: () => inspectLink(url.trim()),
    onSuccess: (r) => {
      setResult(r);
      setAdded(false);
      setError(null);
    },
    onError: (e) => {
      setResult(null);
      setError(toShownError(e));
    },
  });
  const add = useMutation({
    mutationFn: () => addModelLink(url.trim()),
    onSuccess: async () => {
      setAdded(true);
      await qc.invalidateQueries({ queryKey: ["catalog"] });
    },
    onError: (e) => setError(toShownError(e)),
  });

  const found = result !== null && !result.ggufOnly && result.packs.length > 0;
  return (
    <Card title="Add a model from a link">
      <form
        className="flex flex-col gap-3.5"
        onSubmit={(e) => {
          e.preventDefault();
          if (url.trim()) check.mutate();
        }}
      >
        <label htmlFor="model-link" className="text-text-secondary">
          Paste a Hugging Face model page. Onyx Studio looks for Basalt files and checks them against this PC.
        </label>
        <div className="flex flex-wrap gap-2.5">
          <input id="model-link" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://huggingface.co/…" className={`${inputClass} min-w-[240px] flex-1`} />
          <Button type="submit" variant="primary" size="lg" disabled={check.isPending || url.trim() === ""}>
            {check.isPending ? "Checking…" : "Check link"}
          </Button>
        </div>
      </form>
      {error ? <ErrorState message={error.message} details={error.details} fixLabel="Try again" onFix={() => check.mutate()} /> : null}
      {result ? (
        <div className="flex flex-col gap-2.5 rounded-[10px] bg-stone-950 px-4 py-3.5" role="status">
          {found ? (
            <>
              <span className="flex items-center gap-2 font-semibold text-ok">
                <CheckCircle2 size={18} aria-hidden="true" />
                Found Basalt models in this repository
              </span>
              {result.packs.map((p) => {
                const onPc = (local.data ?? []).some((l) => l.file === p.file);
                return (
                  <div key={p.file} className="flex flex-wrap items-center gap-3">
                    <span className="min-w-[200px] flex-1 text-stone-50">
                      {p.file} <span className="text-text-secondary">· {formatBytes(p.totalSize)}</span>
                    </span>
                    {onPc ? <span className="text-xs text-text-secondary">Already on this PC</span> : null}
                  </div>
                );
              })}
              <div className="flex flex-wrap items-center gap-3">
                <Button size="sm" variant="primary" disabled={add.isPending || added} onClick={() => add.mutate()}>
                  {added ? "Added" : add.isPending ? "Adding…" : "Add to my models"}
                </Button>
                {added ? (
                  <Link to="/models" className="text-ember-400">
                    See it in Models
                  </Link>
                ) : null}
              </div>
            </>
          ) : (
            <span className="flex items-start gap-2 text-stone-50">
              <AlertCircle size={18} aria-hidden="true" className="mt-0.5 shrink-0 text-ember-300" />
              {result.message}
            </span>
          )}
        </div>
      ) : (
        <Note>Links to GGUF models (the kind LM Studio uses) get a plain note instead: "This model is made for other apps. Basalt can't run it yet."</Note>
      )}
    </Card>
  );
}

function SourceSwitches() {
  const qc = useQueryClient();
  const sources = useQuery({ queryKey: ["sources"], queryFn: getSources });
  const save = useMutation({
    mutationFn: (next: Sources) => setSources(next),
    onMutate: async (next) => {
      qc.setQueryData(["sources"], next);
    },
    onSettled: () => void qc.invalidateQueries({ queryKey: ["sources"] }),
  });
  const s = sources.data;
  return (
    <Card title="Where models come from" description="The Models screen lists models from the sources switched on here.">
      {sources.error ? <ErrorState message={toShownError(sources.error).message} fixLabel="Try again" onFix={() => void sources.refetch()} /> : null}
      {s
        ? SOURCE_ROWS.map((r) => <SwitchRow key={r.key} title={r.title} description={r.text} checked={s[r.key]} onChange={(v) => save.mutate({ ...s, [r.key]: v })} />)
        : null}
      <div className="flex items-center gap-4 border-t border-stone-850 pt-3.5">
        <div className="flex flex-1 flex-col gap-0.5">
          <span className="font-semibold text-text-secondary">CivitAI</span>
          <span className="leading-snug text-text-secondary">Not available: CivitAI hosts image-generation models, which Basalt doesn't run.</span>
        </div>
        <span aria-hidden="true" className="inline-block h-6 w-11 shrink-0 rounded-full bg-stone-800 opacity-60" />
      </div>
    </Card>
  );
}

function HuggingFaceCard() {
  const info = useQuery({ queryKey: ["app-info"], queryFn: getAppInfo, staleTime: Infinity });
  const [token, setToken] = useState("");
  const [connected, setConnected] = useState(false);
  useEffect(() => {
    let live = true;
    hasHfToken().then((has) => live && setConnected(has)).catch(() => undefined);
    return () => {
      live = false;
    };
  }, []);
  const [error, setError] = useState<ShownError | null>(null);
  const [busy, setBusy] = useState(false);
  const store = STORE_NAMES[info.data?.platform ?? ""] ?? "your computer's secure store";

  async function save() {
    setBusy(true);
    setError(null);
    try {
      await setHfToken(token.trim());
      setConnected(true);
      setToken("");
    } catch (e) {
      setError(toShownError(e));
    } finally {
      setBusy(false);
    }
  }
  async function remove() {
    setBusy(true);
    setError(null);
    try {
      await clearHfToken();
      setConnected(false);
    } catch (e) {
      setError(toShownError(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Card title="Hugging Face account">
      <p className="m-0 leading-normal">Optional. A token gives faster downloads, higher search limits and models that need you to accept a licence first.</p>
      <label htmlFor="hf-token" className="text-[13px] text-text-secondary">
        Access token (read only)
      </label>
      <input
        id="hf-token"
        type="password"
        autoComplete="off"
        value={token}
        onChange={(e) => setToken(e.target.value)}
        placeholder={connected ? "A token is saved. Paste a new one to replace it." : "hf_…"}
        aria-describedby="hf-status"
        className={inputClass}
      />
      <span id="hf-status" className={connected ? "flex items-center gap-2 text-[13px] text-ok" : "text-[13px] text-text-secondary"}>
        {connected ? (
          <>
            <span aria-hidden="true" className="h-2 w-2 rounded-full bg-ok" />
            Connected · stored in {store}
          </>
        ) : (
          "Not connected"
        )}
      </span>
      {error ? <ErrorState message={error.message} details={error.details} fixLabel="Try again" onFix={() => void save()} /> : null}
      <div className="flex flex-wrap items-center gap-2.5">
        <a href="https://huggingface.co/settings/tokens" target="_blank" rel="noreferrer" className="inline-flex min-h-10 items-center text-ember-400">
          Create a token
        </a>
        <span className="ml-auto flex gap-2.5">
          {connected ? (
            <Button variant="ghost" disabled={busy} onClick={() => void remove()}>
              Remove
            </Button>
          ) : null}
          <Button variant="primary" disabled={busy || token.trim() === ""} onClick={() => void save()}>
            Save token
          </Button>
        </span>
      </div>
    </Card>
  );
}

function ModelFolderCard() {
  const locations = useQuery({ queryKey: ["locations"], queryFn: getLocations });
  const drives = useQuery({ queryKey: ["drives"], queryFn: listDrives, staleTime: 60_000 });
  const local = useQuery({ queryKey: ["local-models"], queryFn: listLocalModels });
  const [moving, setMoving] = useState(false);
  const folder = locations.data?.models ?? "";
  const drive = (drives.data ?? []).filter((d) => folder.toLowerCase().startsWith(d.mount.toLowerCase())).sort((a, b) => b.mount.length - a.mount.length)[0];
  const count = local.data?.length ?? 0;
  const speed = drive ? { fastest: "Fast SSD", fast: "SSD", slow: "Slow drive", unknown: "Drive" }[drive.speed] : null;
  return (
    <Card title="Model folder">
      {locations.error ? <ErrorState message={toShownError(locations.error).message} fixLabel="Try again" onFix={() => void locations.refetch()} /> : null}
      <p className="m-0 break-all text-stone-50">{folder || "…"}</p>
      <p className="m-0 text-text-secondary">{[speed, drive ? `${formatBytes(drive.freeBytes)} free` : null, `${count} ${count === 1 ? "model" : "models"}`].filter(Boolean).join(" · ")}</p>
      <Button className="self-start" variant="ghost" onClick={() => setMoving(true)} disabled={!folder}>
        Move to another drive
      </Button>
      <MoveModelsDialog open={moving} onClose={() => setMoving(false)} current={folder} />
    </Card>
  );
}
