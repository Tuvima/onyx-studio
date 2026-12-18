import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Smartphone } from "lucide-react";
import { forgetHost, getHostElsewhere, getPairedHost, getRole, getServerStatus, getSharing, listDevices, removeDevice, setDeviceManage, setDevicesCloud, setSharing, startPairing, startServer, stopServer } from "../../lib/api";
import type { PairingInfo } from "../../lib/api";
import { Button, Card, EmptyState, ErrorState, Switch, toShownError } from "../../components";
import type { ShownError } from "../../components";
import { Note, SwitchRow } from "./ui";

/** Splits the fingerprint into short groups so two people can read it out and compare. */
export function groupFingerprint(fp: string): string {
  return (fp.match(/.{1,4}/g) ?? []).join(" ").toUpperCase();
}

function formatSeen(seconds: number): string {
  if (!seconds) return "Not used yet";
  return `Last used ${new Date(seconds * 1000).toLocaleDateString("en-US", { month: "short", day: "numeric" })}`;
}

export function DevicesTab() {
  const role = useQuery({ queryKey: ["role"], queryFn: getRole });
  if (role.error) return <ErrorState message={toShownError(role.error).message} fixLabel="Try again" onFix={() => void role.refetch()} />;
  if (!role.data) return <p className="m-0 text-text-secondary" aria-busy="true">Loading…</p>;
  return role.data === "client" ? <ClientDevices /> : <HostDevices />;
}

function ClientDevices() {
  const qc = useQueryClient();
  const paired = useQuery({ queryKey: ["paired-host"], queryFn: getPairedHost });
  const forget = useMutation({ mutationFn: forgetHost, onSuccess: () => void qc.invalidateQueries() });
  return (
    <div className="flex max-w-3xl flex-col gap-5">
      <Card title="The PC this device uses" description="This device is a client: the AI runs on another PC and this device talks to it.">
        {paired.data ? (
          <>
            <p className="m-0 text-stone-50">
              {paired.data.hostName} <span className="text-text-secondary">· {paired.data.address}</span>
            </p>
            <p className="m-0 text-xs text-text-secondary">Host fingerprint: {groupFingerprint(paired.data.fingerprint)}</p>
            <Button className="self-start" variant="ghost" disabled={forget.isPending} onClick={() => forget.mutate()}>
              Forget this PC
            </Button>
          </>
        ) : (
          <p className="m-0 text-text-secondary">Not paired with a PC yet. Connect from the Connect screen.</p>
        )}
        {forget.error ? <ErrorState message={toShownError(forget.error).message} /> : null}
      </Card>
    </div>
  );
}

function HostDevices() {
  const qc = useQueryClient();
  const sharing = useQuery({ queryKey: ["sharing"], queryFn: getSharing });
  const devices = useQuery({ queryKey: ["devices"], queryFn: listDevices });
  const status = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus });
  // Server mode (no window) may already be this PC's host; then this window shares nothing and changes nothing.
  const elsewhere = useQuery({ queryKey: ["host-elsewhere"], queryFn: getHostElsewhere }).data === true;
  const [restartNeeded, setRestartNeeded] = useState(false);
  const [pairing, setPairing] = useState<PairingInfo | null>(null);
  const [secondsLeft, setSecondsLeft] = useState(0);
  const [error, setError] = useState<ShownError | null>(null);

  const toggle = useMutation({
    mutationFn: (enabled: boolean) => setSharing(enabled),
    onSuccess: async (next) => {
      setError(null);
      setRestartNeeded(next.restartAi);
      if (!next.enabled) setPairing(null);
      qc.setQueryData(["sharing"], next);
    },
    onError: (e) => setError(toShownError(e)),
  });
  const cloudToggle = useMutation({
    mutationFn: (allowed: boolean) => setDevicesCloud(allowed),
    onSuccess: (next) => {
      setError(null);
      qc.setQueryData(["sharing"], next);
    },
    onError: (e) => setError(toShownError(e)),
  });
  const restart = useMutation({
    mutationFn: async () => {
      await stopServer();
      await startServer();
    },
    onSuccess: async () => {
      setRestartNeeded(false);
      await qc.invalidateQueries({ queryKey: ["server-status"] });
    },
    onError: (e) => setError(toShownError(e)),
  });
  const pair = useMutation({
    mutationFn: startPairing,
    onSuccess: (info) => {
      setError(null);
      setPairing(info);
      setSecondsLeft(info.expiresInSecs);
    },
    onError: (e) => setError(toShownError(e)),
  });
  const manage = useMutation({
    mutationFn: (v: { id: string; on: boolean }) => setDeviceManage(v.id, v.on),
    onSuccess: async () => {
      setError(null);
      await qc.invalidateQueries({ queryKey: ["devices"] });
    },
    onError: (e) => setError(toShownError(e)),
  });
  const remove = useMutation({
    mutationFn: (id: string) => removeDevice(id),
    onSuccess: async () => {
      await qc.invalidateQueries({ queryKey: ["devices"] });
      await qc.invalidateQueries({ queryKey: ["sharing"] });
    },
    onError: (e) => setError(toShownError(e)),
  });

  // The code is only good for a few minutes; count down and hide it when it runs out.
  useEffect(() => {
    if (!pairing) return;
    const t = setInterval(() => setSecondsLeft((s) => Math.max(0, s - 1)), 1000);
    return () => clearInterval(t);
  }, [pairing]);
  useEffect(() => {
    if (pairing && secondsLeft === 0) setPairing(null);
  }, [pairing, secondsLeft]);

  // Newly paired devices show up while the code is on screen.
  useEffect(() => {
    if (!pairing) return;
    const t = setInterval(() => void qc.invalidateQueries({ queryKey: ["devices"] }), 3000);
    return () => clearInterval(t);
  }, [pairing, qc]);

  const on = sharing.data?.enabled ?? false;
  const running = status.data?.state === "running" || status.data?.state === "asleep";
  const mins = Math.floor(secondsLeft / 60);

  return (
    <div className="flex max-w-3xl flex-col gap-5">
      {error ? <ErrorState message={error.message} details={error.details} fixLabel="OK" onFix={() => setError(null)} /> : null}
      {sharing.error ? <ErrorState message={toShownError(sharing.error).message} fixLabel="Try again" onFix={() => void sharing.refetch()} /> : null}
      <Card title="Sharing">
        {elsewhere ? (
          <Note tone="warn">
            Onyx Studio is already running in server mode on this PC (with no window). That copy shares with your devices, so sharing, pairing and the device list are managed there, not in this window. Use the onyx command in a terminal (onyx devices list, onyx pair), or stop server mode and open Onyx Studio again.
          </Note>
        ) : null}
        <SwitchRow
          first
          title="Let other devices use this PC"
          description="Your phone and other computers can chat with the models on this PC. They have to be paired first, and you can remove any of them at any time."
          checked={on}
          disabled={elsewhere || sharing.isLoading || toggle.isPending}
          onChange={(v) => toggle.mutate(v)}
        />
        <SwitchRow
          title="Let paired devices use my cloud models (paid)"
          description="Off by default. If you turn this on, your paired devices can chat with the cloud models you connected on this PC. That costs money on your accounts and sends their messages to those companies."
          checked={sharing.data?.allowDevicesCloud ?? false}
          disabled={elsewhere || sharing.isLoading || cloudToggle.isPending || !on}
          onChange={(v) => cloudToggle.mutate(v)}
        />
        {restartNeeded ? (
          <div role="status" className="flex flex-wrap items-center gap-3 rounded-[10px] bg-stone-950 px-4 py-3.5">
            <span className="min-w-[200px] flex-1 text-stone-50">The AI needs to restart before this change takes effect.</span>
            <Button variant="primary" size="sm" disabled={restart.isPending} onClick={() => restart.mutate()}>
              {restart.isPending ? "Restarting…" : "Restart the AI"}
            </Button>
          </div>
        ) : null}
        {!running && on ? <Note>The AI isn't running right now. Other devices can reach it once it starts.</Note> : null}
      </Card>

      <Card title="Add a device" description="On your phone, choose Scan the code and point the camera at the square. On a computer, choose Connect to a PC and type the 6 digits. It works once, for five minutes.">
        {pairing ? (
          <div className="flex flex-col gap-3">
            <p aria-label={`Pairing code ${pairing.code.split("").join(" ")}`} className="m-0 text-[40px] font-bold leading-none tracking-[0.25em] text-stone-50">
              {pairing.code}
            </p>
            <p className="m-0 text-[13px] text-text-secondary">
              Expires in {mins}:{String(secondsLeft % 60).padStart(2, "0")}
            </p>
            {pairing.qrSvg ? (
              <img
                src={`data:image/svg+xml;utf8,${encodeURIComponent(pairing.qrSvg)}`}
                alt="Pairing QR code. Scan it with Onyx Studio on your phone."
                width={224}
                height={224}
                className="size-56 self-start rounded-lg"
              />
            ) : (
              <p className="m-0 text-[13px] text-text-secondary">A QR code appears here when this PC is on a home network. You can always type the 6 digits instead.</p>
            )}
            <div className="rounded-[10px] bg-stone-950 px-4 py-3.5">
              <p className="m-0 text-[13px] text-text-secondary">This PC's fingerprint. The new device shows the same letters and numbers; check they match before you continue.</p>
              <p className="m-0 mt-1.5 break-all font-mono text-sm text-stone-50" aria-label="Host certificate fingerprint">
                {groupFingerprint(pairing.fingerprint)}
              </p>
            </div>
            <Button className="self-start" variant="ghost" disabled={pair.isPending} onClick={() => pair.mutate()}>
              Get a new code
            </Button>
          </div>
        ) : (
          <Button className="self-start" variant="primary" disabled={elsewhere || !on || pair.isPending} onClick={() => pair.mutate()}>
            {pair.isPending ? "Making a code…" : "Show a pairing code"}
          </Button>
        )}
        {!on ? <p className="m-0 text-[13px] text-text-secondary">Turn on sharing above first.</p> : null}
      </Card>

      <Card title="Paired devices" description={'Every device can chat, start or stop the AI and download models. "Can manage this PC" also lets a device change settings, delete models, update Basalt and measure speed. It is off for new devices, and only you can turn it on, here.'}>
        {devices.error ? (
          <ErrorState message={toShownError(devices.error).message} details={toShownError(devices.error).details} fixLabel="Try again" onFix={() => void devices.refetch()} />
        ) : devices.isLoading ? (
          <p className="m-0 text-text-secondary" aria-busy="true">Loading…</p>
        ) : (devices.data ?? []).length === 0 ? (
          <EmptyState icon={<Smartphone size={28} aria-hidden="true" />} title="No devices paired yet" description="Show a pairing code, then enter it on your phone or another computer." />
        ) : (
          (devices.data ?? []).map((d, i) => (
            <div key={d.id} className={i > 0 ? "flex items-center gap-3 border-t border-stone-850 pt-3" : "flex items-center gap-3"}>
              <div className="flex min-w-0 flex-1 flex-col">
                <span className="font-semibold text-stone-50">{d.name}</span>
                <span className="text-xs text-text-secondary">{formatSeen(d.lastSeen)}</span>
              </div>
              <Switch label={`${d.name} can manage this PC`} checked={d.canManage} disabled={elsewhere || manage.isPending} onChange={(on) => manage.mutate({ id: d.id, on })} />
              <span className="text-xs text-text-secondary">Can manage this PC</span>
              <Button variant="ghost" size="sm" aria-label={`Remove ${d.name}`} disabled={elsewhere || remove.isPending} onClick={() => remove.mutate(d.id)}>
                Remove
              </Button>
            </div>
          ))
        )}
      </Card>
    </div>
  );
}
