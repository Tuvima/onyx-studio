import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getConnectInfo, writeConnectConfig } from "../../lib/api";
import type { ConnectApp, ConnectWriteResult } from "../../lib/api";
import { Badge, Button, Card, Dialog, ErrorState, toShownError } from "../../components";
import { Note } from "./ui";

const SUPPORT: Record<ConnectApp["support"], string> = { yes: "Works", unconfirmed: "Not fully confirmed", no: "Can’t use your AI" };

async function copy(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

function AppCardView({ app }: { app: ConnectApp }) {
  const qc = useQueryClient();
  const [copied, setCopied] = useState<"yes" | "no" | null>(null);
  const [confirm, setConfirm] = useState(false);
  const [done, setDone] = useState<ConnectWriteResult | null>(null);
  const [details, setDetails] = useState(false);
  const write = useMutation({
    mutationFn: (replace: boolean) => writeConnectConfig(app.id, replace),
    onSuccess: (r) => {
      setDone(r);
      setConfirm(false);
      void qc.invalidateQueries({ queryKey: ["connect-info"] });
    },
    onError: () => setConfirm(false),
  });
  return (
    <Card title={app.name} description={app.note}>
      <div className="flex flex-wrap items-center gap-2">
        <Badge>{SUPPORT[app.support]}</Badge>
      </div>
      {app.snippet ? (
        <>
          {app.whereToPut ? <p className="m-0 text-text-secondary">Where it goes: {app.whereToPut}</p> : null}
          <div className="flex flex-wrap gap-2">
            <Button variant="primary" onClick={() => void copy(app.snippet!).then((ok) => setCopied(ok ? "yes" : "no"))}>
              Copy settings
            </Button>
            {app.canWrite ? (
              <Button variant="secondary" disabled={write.isPending} onClick={() => (app.fileExists ? setConfirm(true) : write.mutate(false))}>
                Write it for me
              </Button>
            ) : null}
          </div>
          {copied === "yes" ? <Note tone="ok">Copied.</Note> : null}
          {copied === "no" ? <Note tone="warn">This device wouldn’t let Onyx copy. Open “Show details” and copy the text yourself.</Note> : null}
          {done ? (
            <Note tone="ok">
              Saved to {done.path}.{done.backup ? ` Your old file was kept as ${done.backup}.` : ""}
            </Note>
          ) : null}
          {write.error ? <ErrorState message={toShownError(write.error).message} /> : null}
        </>
      ) : null}
      <button type="button" aria-expanded={details} onClick={() => setDetails(!details)} className="inline-flex min-h-8 cursor-pointer items-center self-start border-0 bg-transparent p-0 text-[13px] text-text-secondary">
        {details ? "Hide details" : "Show details"}
      </button>
      {details ? (
        <div className="flex flex-col gap-2 text-[13px] text-text-secondary">
          {app.snippet ? <pre className="m-0 overflow-auto whitespace-pre-wrap break-words rounded-lg bg-stone-950 p-3 text-stone-200">{app.snippet}</pre> : null}
          {app.configPath ? <span>Settings file: {app.configPath}</span> : null}
          <span>Where this comes from:</span>
          <ul className="m-0 list-none p-0">
            {app.docUrls.map((u) => (
              <li key={u} className="break-all">
                {u}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      <Dialog
        open={confirm}
        onClose={() => setConfirm(false)}
        title={`Replace your ${app.name} settings file?`}
        description={`There is already a file at ${app.configPath}. Onyx will save a copy of it next to the original first, then replace it with the settings above. Anything in your old file that isn’t in these settings will be gone until you put the copy back.`}
        footer={
          <>
            <Button variant="ghost" onClick={() => setConfirm(false)}>
              Leave it alone
            </Button>
            <Button variant="primary" disabled={write.isPending} onClick={() => write.mutate(true)}>
              Save a copy, then replace
            </Button>
          </>
        }
      />
    </Card>
  );
}

/** Settings > Connect an app: the address and model name coding apps need, with settings to copy for each. */
export function ConnectTab() {
  const info = useQuery({ queryKey: ["connect-info"], queryFn: getConnectInfo });
  const d = info.data;
  if (info.error) return <ErrorState message={toShownError(info.error).message} fixLabel="Try again" onFix={() => void info.refetch()} />;
  if (!d) return <p className="m-0 text-text-secondary" aria-busy="true">Loading…</p>;
  return (
    <div className="flex max-w-3xl flex-col gap-5">
      <Card title="Your AI’s address" description="Coding apps that can talk to an OpenAI-style server can use the AI on this PC. Nothing leaves your computer.">
        <p className="m-0 text-stone-50">
          Address: <code>{d.address}</code>
        </p>
        <p className="m-0 text-stone-50">
          Model name: <code>{d.model}</code>
        </p>
        {d.running ? null : <Note tone="warn">Your AI isn’t running yet. Start it from the Models screen, then come back: the address and model name below are placeholders until it is.</Note>}
        {d.needsKey ? <Note>Sharing with other devices is on, so the engine asks for its key. Onyx doesn’t show that key.</Note> : null}
      </Card>
      {d.apps.map((a) => (
        <AppCardView key={a.id} app={a} />
      ))}
    </div>
  );
}
