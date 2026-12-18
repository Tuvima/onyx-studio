import { useEffect, useState } from "react";
import { useNavigate } from "react-router";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Monitor, QrCode, RefreshCw, X } from "lucide-react";
import { cancelScan, findHosts, getPairedHost, pairWithHost, pairWithQr, scanPairingCode } from "../../lib/api";
import type { FoundHost } from "../../lib/api";
import { Badge, Button, ErrorState, Progress, cx, toShownError } from "../../components";
import type { ShownError } from "../../components";
import { saveSetupState } from "../setup/setupApi";
import { SETUP_STATE_KEY } from "../setup/useNeedsSetup";
import { CodeInput } from "./CodeInput";
import { getPhoneName, savePhoneName } from "./phoneName";
import "../../styles/phone.css";

/**
 * First screen on a phone (route `/connect`): find your PC by scanning the QR code on its screen, or by
 * picking it from the list and typing the 6-digit code. Cloud models can be added later in Settings.
 */
export function PhoneConnect() {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const hosts = useQuery({ queryKey: ["found-hosts"], queryFn: findHosts, staleTime: 0 });
  const paired = useQuery({ queryKey: ["paired-host"], queryFn: getPairedHost });

  const [scanning, setScanning] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
  const [typed, setTyped] = useState<string | null>(null);
  const [code, setCode] = useState("");
  const [name, setName] = useState(getPhoneName);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ShownError | null>(null);

  const found: FoundHost[] = hosts.data ?? [];
  const address = typed !== null ? typed.trim() : (selected ?? found[0]?.address ?? "");
  const hostName = found.find((h) => h.address === address)?.name ?? (address || "your PC");

  // The camera is drawn behind the page, so the page must be see-through while it runs.
  useEffect(() => {
    document.documentElement.classList.toggle("onyx-scanning", scanning);
    return () => document.documentElement.classList.remove("onyx-scanning");
  }, [scanning]);

  async function paired_() {
    await qc.invalidateQueries({ queryKey: ["paired-host"] });
    setCode("");
  }

  async function scan() {
    setError(null);
    setScanning(true);
    try {
      const text = await scanPairingCode();
      setScanning(false);
      if (text === null) return;
      setBusy(true);
      savePhoneName(name);
      await pairWithQr(text, name.trim() || getPhoneName());
      await paired_();
    } catch (e) {
      setError(toShownError(e));
    } finally {
      setScanning(false);
      setBusy(false);
    }
  }

  async function connect() {
    setBusy(true);
    setError(null);
    try {
      savePhoneName(name);
      await pairWithHost(address, code, name.trim() || getPhoneName(), found.find((h) => h.address === address)?.fingerprint ?? null);
      await paired_();
    } catch (e) {
      setError(toShownError(e));
    } finally {
      setBusy(false);
    }
  }

  async function finish(to: string) {
    await saveSetupState({ done: true, step: 2 });
    await qc.invalidateQueries({ queryKey: SETUP_STATE_KEY });
    navigate(to);
  }

  if (scanning) {
    return (
      <div className="fixed inset-0 z-50 flex flex-col justify-between" data-testid="scan-overlay">
        <p role="status" className="m-0 bg-stone-950/85 px-5 pb-4 pt-[max(1.25rem,env(safe-area-inset-top))] text-center text-lg font-semibold text-stone-50">
          Point the camera at the square on your PC
        </p>
        <div aria-hidden="true" className="mx-auto size-64 rounded-2xl border-4 border-ember-500" />
        <div className="flex justify-center bg-stone-950/85 px-5 pb-[max(1.25rem,env(safe-area-inset-bottom))] pt-4">
          <Button variant="secondary" size="lg" className="min-h-12 min-w-40" leading={<X size={18} aria-hidden="true" />} onClick={() => void cancelScan()}>
            Cancel
          </Button>
        </div>
      </div>
    );
  }

  return (
    <div className="flex min-h-dvh flex-col gap-6 bg-stone-950 px-4 pb-[max(1.5rem,env(safe-area-inset-bottom))] pt-[max(1.25rem,env(safe-area-inset-top))] text-stone-200">
      <img src="/brand/onyx-studio-wordmark-on-dark.svg" alt="Onyx Studio" className="h-6 w-auto self-start" />
      <div className="flex flex-col gap-2">
        <h1 className="m-0 text-[28px] font-semibold leading-tight text-stone-50">Connect to your PC</h1>
        <p className="m-0 leading-normal">Your AI runs on your PC at home. This phone chats with it over your home Wi-Fi.</p>
      </div>

      {paired.data ? (
        <section aria-label="Connected" className="flex flex-col gap-4 rounded-xl border border-ember-500 bg-stone-900 p-4">
          <div className="flex items-center gap-3">
            <Badge tone="ok">Connected</Badge>
            <span className="min-w-0 truncate text-stone-50">{paired.data.hostName}</span>
          </div>
          <Button variant="primary" size="lg" className="min-h-12" onClick={() => void finish("/chat")}>
            Start chatting
          </Button>
        </section>
      ) : (
        <>
          <section aria-labelledby="scan-h" className="flex flex-col gap-3 rounded-xl border border-ember-500 bg-stone-900 p-4">
            <h2 id="scan-h" className="m-0 text-lg font-semibold text-stone-50">
              Scan the code on your PC
            </h2>
            <p className="m-0 leading-normal text-text-secondary">On your PC, open Onyx Studio, then Settings, then Devices, and choose Show a pairing code.</p>
            <Button variant="primary" size="lg" className="min-h-12" disabled={busy} leading={<QrCode size={18} aria-hidden="true" />} onClick={() => void scan()}>
              {busy ? "Connecting…" : "Scan the code"}
            </Button>
          </section>

          <section aria-labelledby="list-h" className="flex flex-col gap-3 rounded-xl border border-stone-850 bg-stone-900 p-4">
            <h2 id="list-h" className="m-0 text-lg font-semibold text-stone-50">
              Or type the code
            </h2>
            {hosts.isLoading ? (
              <>
                <p className="m-0 text-text-secondary">Looking for your PC on your Wi-Fi…</p>
                <Progress label="Looking for your PC" />
              </>
            ) : found.length > 0 && typed === null ? (
              <div role="radiogroup" aria-label="PCs on your Wi-Fi" className="flex flex-col gap-2">
                {found.map((h) => {
                  const on = h.address === address;
                  return (
                    <button
                      key={h.address}
                      type="button"
                      role="radio"
                      aria-checked={on}
                      onClick={() => setSelected(h.address)}
                      className={cx("flex min-h-14 w-full cursor-pointer items-center gap-3 rounded-[10px] border bg-stone-850 p-3 text-left text-inherit", on ? "border-ember-500" : "border-transparent")}
                    >
                      <Monitor size={24} strokeWidth={1.6} aria-hidden="true" className="shrink-0 text-stone-200" />
                      <span className="flex min-w-0 flex-1 flex-col">
                        <span className="truncate font-semibold text-stone-50">{h.name}</span>
                        <span className="truncate text-xs text-text-secondary">{h.address}</span>
                      </span>
                    </button>
                  );
                })}
              </div>
            ) : (
              <p className="m-0 leading-normal text-text-secondary">Connect to your home Wi-Fi to reach your PC. If you are, make sure Onyx Studio is open on it with sharing on, or type its address.</p>
            )}
            {typed !== null ? (
              <label className="flex flex-col gap-1.5">
                <span className="font-semibold text-stone-50">Address of your PC</span>
                <input
                  value={typed}
                  onChange={(e) => setTyped(e.target.value)}
                  inputMode="url"
                  autoCapitalize="none"
                  autoCorrect="off"
                  placeholder="For example 192.168.1.20"
                  className="min-h-12 rounded-lg border border-stone-700 bg-stone-950 px-3 text-base text-stone-50"
                />
              </label>
            ) : null}
            <div className="flex flex-col gap-2.5">
              <span className="font-semibold text-stone-50">Enter the 6-digit code shown on {hostName}</span>
              <CodeInput value={code} onChange={setCode} />
            </div>
            <label className="flex flex-col gap-1.5">
              <span className="text-text-secondary">Name for this phone</span>
              <input value={name} onChange={(e) => setName(e.target.value)} maxLength={40} className="min-h-12 rounded-lg border border-stone-700 bg-stone-950 px-3 text-base text-stone-50" />
            </label>
            <div className="flex flex-wrap items-center gap-2">
              <Button variant="primary" size="lg" className="min-h-12" disabled={busy || code.length !== 6 || !address} onClick={() => void connect()}>
                {busy ? "Connecting…" : "Connect"}
              </Button>
              <Button variant="ghost" size="lg" className="min-h-12" leading={<RefreshCw size={14} aria-hidden="true" />} disabled={hosts.isFetching} onClick={() => void hosts.refetch()}>
                Look again
              </Button>
              <button type="button" className="min-h-11 cursor-pointer border-0 bg-transparent px-2 text-text-secondary underline" onClick={() => setTyped(typed === null ? "" : null)}>
                {typed === null ? "Type an address" : "Use the list"}
              </button>
            </div>
          </section>
        </>
      )}

      {error ? <ErrorState message={error.message} details={error.details} fixLabel={error.fix && error.fix.length < 30 ? error.fix : "Dismiss"} onFix={() => setError(null)} /> : null}

      {!paired.data ? (
        <div className="mt-auto flex flex-col gap-2">
          <p className="m-0 leading-normal text-text-secondary">No PC? You can chat with a cloud AI using your own key (paid by you, and your messages go to that company).</p>
          <Button variant="secondary" size="lg" className="min-h-12" onClick={() => void finish("/settings?tab=cloud")}>
            Use a cloud AI instead
          </Button>
        </div>
      ) : null}
    </div>
  );
}
