import { useRef, useState } from "react";
import { Link, useNavigate } from "react-router";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Monitor, RefreshCw } from "lucide-react";
import { connectProvider, findHosts, getHardwareReport, getPairedHost, listProviders, pairWithHost } from "../../lib/api";
import type { FoundHost, ProviderKind } from "../../lib/api";
import { Badge, Button, Dialog, ErrorState, Progress, cx, toShownError } from "../../components";
import type { ShownError } from "../../components";
import { SetupShell, Title } from "../setup/SetupShell";
import { saveSetupState } from "../setup/setupApi";
import { SETUP_STATE_KEY } from "../setup/useNeedsSetup";

const PROVIDERS: { kind: ProviderKind; label: string; keyHelp: string }[] = [
  { kind: "openai", label: "OpenAI", keyHelp: "platform.openai.com, under API keys" },
  { kind: "anthropic", label: "Anthropic", keyHelp: "console.anthropic.com, under API keys" },
  { kind: "gemini", label: "Google Gemini", keyHelp: "aistudio.google.com, under Get API key" },
  { kind: "openrouter", label: "OpenRouter", keyHelp: "openrouter.ai, under Keys" },
];

/** Six one-digit boxes that also accept a pasted code. */
export function CodeInput({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const refs = useRef<(HTMLInputElement | null)[]>([]);
  const digits = Array.from({ length: 6 }, (_, i) => value[i] ?? "");

  function set(i: number, raw: string) {
    const clean = raw.replace(/\D/g, "");
    if (clean.length === 0) {
      onChange(digits.map((d, j) => (j === i ? "" : d)).join("").replace(/\s/g, ""));
      return;
    }
    const next = (value.slice(0, i) + clean).slice(0, 6);
    onChange(next);
    refs.current[Math.min(next.length, 5)]?.focus();
  }

  return (
    <div className="flex flex-wrap gap-2">
      {digits.map((d, i) => (
        <input
          key={i}
          ref={(el) => {
            refs.current[i] = el;
          }}
          value={d}
          inputMode="numeric"
          autoComplete="one-time-code"
          aria-label={`Digit ${i + 1}`}
          onChange={(e) => set(i, e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Backspace" && !d && i > 0) refs.current[i - 1]?.focus();
          }}
          className="h-[60px] w-[52px] rounded-lg border border-stone-700 bg-stone-950 text-center text-2xl text-stone-50"
        />
      ))}
    </div>
  );
}

/** Client screen (route `/connect`): connect to a host PC with a pairing code, or add a cloud AI key. */
export function ConnectRoute() {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const report = useQuery({ queryKey: ["hardware-report"], queryFn: () => getHardwareReport() });
  const hosts = useQuery({ queryKey: ["found-hosts"], queryFn: findHosts, staleTime: 0 });
  const providers = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const paired = useQuery({ queryKey: ["paired-host"], queryFn: getPairedHost });

  const [selected, setSelected] = useState<string | null>(null);
  const [typedAddress, setTypedAddress] = useState<string | null>(null);
  const [code, setCode] = useState("");
  const [pairing, setPairing] = useState(false);
  const [pairError, setPairError] = useState<ShownError | null>(null);
  const [cloud, setCloud] = useState<{ kind: ProviderKind; label: string; help: string } | null>(null);
  const [key, setKey] = useState("");
  const [baseUrl, setBaseUrl] = useState("");
  const [cloudBusy, setCloudBusy] = useState(false);
  const [cloudError, setCloudError] = useState<ShownError | null>(null);

  const family = report.data?.os.family;
  const kind = family === "macos" ? "Mac" : family === "windows" ? "PC" : "computer";
  const found: FoundHost[] = hosts.data ?? [];
  const address = typedAddress !== null ? typedAddress.trim() : (selected ?? found[0]?.address ?? "");
  const hostName = found.find((h) => h.address === address)?.name ?? (address || "the host PC");
  const connectedProviders = (providers.data ?? []).filter((p) => p.connected);
  const canContinue = !!paired.data || connectedProviders.length > 0;

  async function connect() {
    setPairing(true);
    setPairError(null);
    try {
      await pairWithHost(address, code, `${report.data?.os.name ?? "This"} ${kind}`, found.find((h) => h.address === address)?.fingerprint ?? null);
      await qc.invalidateQueries({ queryKey: ["paired-host"] });
      setCode("");
    } catch (e) {
      setPairError(toShownError(e));
    } finally {
      setPairing(false);
    }
  }

  async function addCloud() {
    if (!cloud) return;
    setCloudBusy(true);
    setCloudError(null);
    try {
      await connectProvider(cloud.kind, key, cloud.kind === "compat" ? { label: cloud.label, baseUrl } : undefined);
      setKey("");
      setBaseUrl("");
      setCloud(null);
      await qc.invalidateQueries({ queryKey: ["providers"] });
    } catch (e) {
      setCloudError(toShownError(e));
    } finally {
      setCloudBusy(false);
    }
  }

  async function done() {
    await saveSetupState({ done: true, step: 2 });
    await qc.invalidateQueries({ queryKey: SETUP_STATE_KEY });
    navigate("/chat");
  }

  return (
    <SetupShell
      headerNote={`Setting up this ${kind}`}
      footer={
        <>
          <Link to="/setup" className="inline-flex min-h-11 items-center rounded-lg border border-stone-700 px-5 text-stone-200 no-underline hover:bg-stone-850">
            Back to the hardware check
          </Link>
          <span className="self-center text-text-secondary">You can do both, and add more later in Settings.</span>
          <Button variant="primary" size="lg" disabled={!canContinue} onClick={() => void done()}>
            Continue to chat
          </Button>
        </>
      }
    >
      <div className="flex w-full flex-col gap-7">
        <Title sub={`Running models needs an NVIDIA RTX 50-series graphics card. You can still chat, browse models and change settings here by connecting to a PC that has one, or by using a cloud AI.`}>
          This {kind} can&apos;t run AI models, but it can use them
        </Title>
        <div className="flex flex-wrap items-stretch gap-6">
          <section aria-labelledby="host-h" className="flex min-w-0 flex-[3_1_480px] flex-col gap-[18px] rounded-xl border border-ember-500 bg-stone-900 p-6">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <h2 id="host-h" className="m-0 text-xl font-semibold text-stone-50">
                Connect to a host PC on your network
              </h2>
              <span className="text-[13px] font-semibold text-ember-400">Recommended</span>
            </div>
            {paired.data ? (
              <div className="flex items-center gap-3 rounded-[10px] bg-stone-850 p-4">
                <Badge tone="ok">Connected</Badge>
                <span className="text-stone-50">{paired.data.hostName}</span>
              </div>
            ) : (
              <>
                {hosts.isLoading ? (
                  <>
                    <p className="m-0 text-text-secondary">Looking for a host PC on your network…</p>
                    <Progress label="Looking for a host PC" />
                  </>
                ) : hosts.isError ? (
                  <ErrorState message={toShownError(hosts.error).message} fixLabel="Look again" onFix={() => void hosts.refetch()} details={toShownError(hosts.error).details} />
                ) : found.length > 0 ? (
                  <>
                    <p className="m-0 text-text-secondary">
                      Onyx Studio found {found.length === 1 ? "one PC" : `${found.length} PCs`} on your home network:
                    </p>
                    <div role="radiogroup" aria-label="Host PCs" className="flex flex-col gap-2">
                      {found.map((h) => {
                        const on = typedAddress === null && h.address === address;
                        return (
                          <button
                            key={h.address}
                            type="button"
                            role="radio"
                            aria-checked={on}
                            onClick={() => {
                              setSelected(h.address);
                              setTypedAddress(null);
                            }}
                            className={cx("flex w-full cursor-pointer flex-wrap items-center gap-4 rounded-[10px] border bg-stone-850 p-4 text-left text-inherit", on ? "border-ember-500" : "border-transparent")}
                          >
                            <Monitor size={32} strokeWidth={1.6} aria-hidden="true" className="shrink-0 text-stone-200" />
                            <span className="flex min-w-[200px] flex-1 flex-col gap-0.5">
                              <span className="text-[15px] font-semibold text-stone-50">{h.name}</span>
                              <span className="text-text-secondary">{h.address}</span>
                            </span>
                            <span className="inline-flex items-center gap-1.5 text-[13px] text-ok">
                              <span aria-hidden="true" className="h-2 w-2 rounded-full bg-ok" />
                              Online
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </>
                ) : typedAddress === null ? (
                  <p className="m-0 text-text-secondary">No host PC found on your network yet. Make sure Onyx Studio is open on it and sharing is on, or type its address.</p>
                ) : null}
                {typedAddress !== null ? (
                  <label className="flex flex-col gap-1.5">
                    <span className="font-semibold text-stone-50">Address of the host PC</span>
                    <input
                      value={typedAddress}
                      onChange={(e) => setTypedAddress(e.target.value)}
                      placeholder="For example 192.168.1.20:7878"
                      className="min-h-11 rounded-lg border border-stone-700 bg-stone-950 px-3 text-stone-50"
                    />
                  </label>
                ) : null}
                <div className="flex flex-col gap-2.5">
                  <span id="code-label" className="font-semibold text-stone-50">
                    Enter the 6-digit code shown on {hostName}
                  </span>
                  <CodeInput value={code} onChange={setCode} />
                  <span className="text-text-secondary">On the host PC, open Onyx Studio and go to Settings, then Other devices, then Pair a device.</span>
                </div>
                {pairError ? <ErrorState message={pairError.message} details={pairError.details} fixLabel={pairError.fix && pairError.fix.length < 30 ? pairError.fix : "Try again"} onFix={() => void connect()} /> : null}
                <div className="mt-auto flex flex-wrap items-center gap-3">
                  <Button variant="primary" size="lg" disabled={pairing || code.length !== 6 || !address} onClick={() => void connect()}>
                    {pairing ? "Connecting…" : "Connect"}
                  </Button>
                  <button
                    type="button"
                    className="min-h-11 cursor-pointer border-0 bg-transparent px-3 text-text-secondary underline"
                    onClick={() => setTypedAddress(typedAddress === null ? "" : null)}
                  >
                    {typedAddress === null ? "Type an address instead" : "Use a PC from the list"}
                  </button>
                  <Button variant="ghost" size="md" leading={<RefreshCw size={14} aria-hidden="true" />} disabled={hosts.isFetching} onClick={() => void hosts.refetch()}>
                    Look again
                  </Button>
                </div>
              </>
            )}
          </section>
          <section aria-labelledby="cloud-h" className="flex min-w-0 flex-[2_1_340px] flex-col gap-4 rounded-xl border border-stone-850 bg-stone-900 p-6">
            <h2 id="cloud-h" className="m-0 text-xl font-semibold text-stone-50">
              Or use a cloud AI
            </h2>
            <p className="m-0 leading-normal">Connect a service with your own API key. Your messages are sent to that company, and it charges you per use.</p>
            <div className="grid grid-cols-2 gap-2.5">
              {PROVIDERS.map((p) => {
                const isOn = connectedProviders.some((c) => c.kind === p.kind);
                return (
                  <button
                    key={p.kind}
                    type="button"
                    onClick={() => {
                      setCloud({ kind: p.kind, label: p.label, help: p.keyHelp });
                      setCloudError(null);
                    }}
                    className="flex min-h-[52px] cursor-pointer flex-col items-center justify-center gap-0.5 rounded-lg border border-stone-800 bg-stone-850 text-stone-50"
                  >
                    {p.label}
                    {isOn ? <span className="text-xs text-ok">Connected</span> : null}
                  </button>
                );
              })}
            </div>
            <button
              type="button"
              onClick={() => {
                setCloud({ kind: "compat", label: "", help: "your service's website" });
                setCloudError(null);
              }}
              className="min-h-11 cursor-pointer rounded-lg border border-dashed border-stone-700 bg-transparent text-stone-200"
            >
              Another service that works like OpenAI&apos;s
            </button>
            <p className="m-0 leading-normal text-text-secondary">A ChatGPT Plus or Claude Pro subscription usually doesn&apos;t include an API key. We&apos;ll show you where to get one.</p>
          </section>
        </div>
      </div>
      <Dialog
        open={cloud !== null}
        onClose={() => setCloud(null)}
        title={cloud?.kind === "compat" ? "Add another service" : `Connect ${cloud?.label ?? ""}`}
        description={`Paid per use. Your messages are sent to the company. Get a key at ${cloud?.help ?? ""}. It's kept in your computer's secure store, never in a file.`}
        footer={
          <>
            <Button variant="ghost" onClick={() => setCloud(null)}>
              Cancel
            </Button>
            <Button variant="primary" disabled={cloudBusy || !key.trim() || (cloud?.kind === "compat" && (!baseUrl.trim() || !cloud.label.trim()))} onClick={() => void addCloud()}>
              {cloudBusy ? "Checking…" : "Connect"}
            </Button>
          </>
        }
      >
        {cloud?.kind === "compat" ? (
          <>
            <label className="flex flex-col gap-1.5">
              <span className="text-text-secondary">Name</span>
              <input value={cloud.label} onChange={(e) => setCloud({ ...cloud, label: e.target.value })} className="min-h-10 rounded-lg border border-stone-700 bg-stone-950 px-3 text-stone-50" />
            </label>
            <label className="flex flex-col gap-1.5">
              <span className="text-text-secondary">Address</span>
              <input
                value={baseUrl}
                onChange={(e) => setBaseUrl(e.target.value)}
                placeholder="https://api.example.com/v1"
                className="min-h-10 rounded-lg border border-stone-700 bg-stone-950 px-3 text-stone-50"
              />
            </label>
          </>
        ) : null}
        <label className="flex flex-col gap-1.5">
          <span className="text-text-secondary">API key</span>
          <input
            type="password"
            autoComplete="off"
            value={key}
            onChange={(e) => setKey(e.target.value)}
            className="min-h-10 rounded-lg border border-stone-700 bg-stone-950 px-3 text-stone-50"
          />
        </label>
        {cloudError ? <ErrorState message={cloudError.message} details={cloudError.details} fixLabel="Try again" onFix={() => void addCloud()} /> : null}
      </Dialog>
    </SetupShell>
  );
}
