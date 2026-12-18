import { useState } from "react";
import { Link } from "react-router";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { forgetHost, getAppInfo, getMetrics, getPairedHost, getServerStatus } from "../../lib/api";
import { Badge, Button, Card, ErrorState, toShownError, useModelDirectory } from "../../components";
import { getPhoneName, savePhoneName } from "../connect/phoneName";
import { groupFingerprint } from "./DevicesTab";

/** Settings on a phone: the PC this phone uses (and how it is doing), this phone's name, and About. */
export function PhoneTab() {
  const qc = useQueryClient();
  const paired = useQuery({ queryKey: ["paired-host"], queryFn: getPairedHost });
  const info = useQuery({ queryKey: ["app-info"], queryFn: getAppInfo });
  const forget = useMutation({ mutationFn: forgetHost, onSuccess: () => void qc.invalidateQueries() });
  const [name, setName] = useState(getPhoneName);
  const [saved, setSaved] = useState(false);

  return (
    <div className="flex flex-col gap-4">
      <Card title="Your PC" description={paired.data ? "This phone chats with the AI on this PC, over your home Wi-Fi." : undefined}>
        {paired.data ? (
          <>
            <p className="m-0 text-stone-50">
              {paired.data.hostName} <span className="text-text-secondary">· {paired.data.address}</span>
            </p>
            <PcStatus />
            <p className="m-0 break-all text-xs text-text-secondary">Fingerprint: {groupFingerprint(paired.data.fingerprint)}</p>
            <Button className="self-start" variant="ghost" disabled={forget.isPending} onClick={() => forget.mutate()}>
              Unpair this phone
            </Button>
          </>
        ) : (
          <>
            <p className="m-0 leading-normal text-text-secondary">Not connected to a PC. Connect to your home Wi-Fi to reach your PC.</p>
            <Link to="/connect" className="inline-flex min-h-11 items-center self-start rounded-lg bg-ember-500 px-4 font-semibold text-stone-950 no-underline hover:bg-ember-400">
              Connect to your PC
            </Link>
          </>
        )}
        <p className="m-0 text-xs leading-normal text-text-secondary">While paired, this phone uses your PC's models (and its cloud models only if you allowed that on the PC). Cloud keys saved on this phone are used only while it isn't paired.</p>
        {forget.error ? <ErrorState message={toShownError(forget.error).message} /> : null}
      </Card>

      <Card title="This phone" description="This name is shown on your PC's list of paired devices the next time you pair.">
        <label className="flex flex-col gap-1.5">
          <span className="text-text-secondary">Name</span>
          <input
            value={name}
            maxLength={40}
            onChange={(e) => {
              setName(e.target.value);
              setSaved(false);
            }}
            className="min-h-11 rounded-lg border border-stone-700 bg-stone-950 px-3 text-stone-50"
          />
        </label>
        <Button
          className="self-start"
          variant="secondary"
          disabled={!name.trim()}
          onClick={() => {
            savePhoneName(name);
            setSaved(true);
          }}
        >
          Save name
        </Button>
        {saved ? <span role="status" className="text-ok">Saved</span> : null}
      </Card>

      <Card title="About">
        <p className="m-0 text-stone-50">
          Onyx Studio {info.data?.version ?? ""} <span className="text-text-secondary">· {info.data?.platform === "ios" ? "iPhone" : "Android"}</span>
        </p>
        <p className="m-0 leading-normal text-text-secondary">Free and open source (MIT licence). No tracking, and no Onyx server in between: this phone talks only to your PC or to a cloud service you connected.</p>
      </Card>
    </div>
  );
}

/** A compact status card for the PC's AI (replaces the Dashboard on a phone). */
function PcStatus() {
  const status = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus, refetchInterval: 5000 });
  const running = status.data?.state === "running";
  const metrics = useQuery({ queryKey: ["metrics-phone"], queryFn: getMetrics, enabled: running, refetchInterval: 5000 });
  const directory = useModelDirectory();
  if (status.isError) return <p className="m-0 text-text-secondary">Can't reach your PC right now. Connect to your home Wi-Fi to reach your PC.</p>;
  if (!status.data) return <p className="m-0 text-text-secondary" aria-busy="true">Checking your AI…</p>;
  const s = status.data;
  const name = directory.describe({ provider: "local", model: s.model ?? "" }).name;
  const label =
    s.state === "running" || s.state === "external" ? `${name} is running` : s.state === "starting" ? `Starting ${name}…` : s.state === "asleep" ? "Your AI is asleep and wakes when you chat" : s.state === "crashed" ? "Your AI stopped" : "Your AI is stopped";
  return (
    <div role="status" className="flex flex-col gap-1 rounded-[10px] bg-stone-950 p-3">
      <span className="flex items-center gap-2 font-semibold text-stone-50">
        <Badge tone={s.state === "running" || s.state === "external" ? "ok" : "neutral"}>{s.state === "running" || s.state === "external" ? "On" : "Off"}</Badge>
        {label}
      </span>
      {metrics.data?.tokSLast ? <span className="text-xs text-text-secondary">{Math.round(metrics.data.tokSLast)} tokens per second</span> : null}
    </div>
  );
}
