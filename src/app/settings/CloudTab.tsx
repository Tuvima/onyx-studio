import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Cloud } from "lucide-react";
import { connectProvider, disconnectProvider, listProviders } from "../../lib/api";
import type { ProviderConnection, ProviderKind } from "../../lib/api";
import { Badge, Button, Card, Dialog, EmptyState, ErrorState, toShownError } from "../../components";
import type { ShownError } from "../../components";
import { Note, inputClass } from "./ui";

export const CLOUD_PROVIDERS: { kind: ProviderKind; label: string; keyHelp: string }[] = [
  { kind: "openai", label: "OpenAI", keyHelp: "platform.openai.com, under API keys" },
  { kind: "anthropic", label: "Anthropic", keyHelp: "console.anthropic.com, under API keys" },
  { kind: "gemini", label: "Google Gemini", keyHelp: "aistudio.google.com, under Get API key" },
  { kind: "openrouter", label: "OpenRouter", keyHelp: "openrouter.ai, under Keys" },
  { kind: "compat", label: "Another service (OpenAI-compatible)", keyHelp: "the service's own settings page" },
];

/** Settings > Cloud models: connect or disconnect providers. Keys go into a password field and are never shown back. */
export function CloudTab() {
  const qc = useQueryClient();
  const providers = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const [adding, setAdding] = useState<(typeof CLOUD_PROVIDERS)[number] | null>(null);
  const [key, setKey] = useState("");
  const [label, setLabel] = useState("");
  const [baseUrl, setBaseUrl] = useState("");
  const [error, setError] = useState<ShownError | null>(null);
  const [pageError, setPageError] = useState<ShownError | null>(null);

  function close() {
    setAdding(null);
    setKey("");
    setLabel("");
    setBaseUrl("");
    setError(null);
  }

  const connect = useMutation({
    mutationFn: () => {
      if (!adding) throw new Error("Pick a provider first.");
      return connectProvider(adding.kind, key.trim(), adding.kind === "compat" ? { label: label.trim() || "Custom provider", baseUrl: baseUrl.trim() } : undefined);
    },
    onSuccess: async () => {
      // The key is gone from this screen as soon as it is sent.
      close();
      await qc.invalidateQueries({ queryKey: ["providers"] });
      await qc.invalidateQueries({ queryKey: ["cloud-models"] });
    },
    onError: (e) => {
      setKey("");
      setError(toShownError(e));
    },
  });
  const disconnect = useMutation({
    mutationFn: (id: string) => disconnectProvider(id),
    onSuccess: async () => {
      setPageError(null);
      await qc.invalidateQueries({ queryKey: ["providers"] });
      await qc.invalidateQueries({ queryKey: ["cloud-models"] });
    },
    onError: (e) => setPageError(toShownError(e)),
  });

  const connected = (providers.data ?? []).filter((p) => p.connected);
  const byKind = (kind: ProviderKind): ProviderConnection[] => connected.filter((p) => p.kind === kind);
  const needsBase = adding?.kind === "compat";
  const canSubmit = key.trim() !== "" && (!needsBase || baseUrl.trim() !== "") && !connect.isPending;

  return (
    <div className="flex max-w-3xl flex-col gap-5">
      <Note tone="warn">Cloud models are paid by you to the provider, and what you type is sent off this PC. Keys are kept in your computer's secure store, never in a file or a log.</Note>
      {providers.error ? <ErrorState message={toShownError(providers.error).message} details={toShownError(providers.error).details} fixLabel="Try again" onFix={() => void providers.refetch()} /> : null}
      {pageError ? <ErrorState message={pageError.message} details={pageError.details} fixLabel="OK" onFix={() => setPageError(null)} /> : null}
      <Card title="Providers" description="Connect the services you already pay for. Their models appear in the model picker under Cloud.">
        {providers.isLoading ? (
          <p className="m-0 text-text-secondary" aria-busy="true">Loading…</p>
        ) : (
          CLOUD_PROVIDERS.map((p, i) => {
            const conns = byKind(p.kind);
            return (
              <div key={p.kind} className={i > 0 ? "flex flex-col gap-2 border-t border-stone-850 pt-3.5" : "flex flex-col gap-2"}>
                <div className="flex flex-wrap items-center gap-3">
                  <span className="min-w-[160px] flex-1 font-semibold text-stone-50">{p.label}</span>
                  {p.kind !== "compat" && conns.length > 0 ? <Badge tone="ok">Connected</Badge> : null}
                  {p.kind === "compat" || conns.length === 0 ? (
                    <Button size="sm" variant={conns.length === 0 ? "primary" : "ghost"} onClick={() => setAdding(p)}>
                      {conns.length === 0 ? "Connect" : "Add another"}
                    </Button>
                  ) : null}
                </div>
                {conns.map((c) => (
                  <div key={c.id} className="flex flex-wrap items-center gap-3 rounded-lg bg-stone-950 px-3 py-2">
                    <span className="flex-1 text-stone-200">
                      {p.kind === "compat" ? c.label : "Key saved"}
                      {c.baseUrl ? <span className="ml-2 text-xs text-text-secondary">{c.baseUrl}</span> : null}
                    </span>
                    <Button size="sm" variant="ghost" aria-label={`Disconnect ${c.label}`} disabled={disconnect.isPending} onClick={() => disconnect.mutate(c.id)}>
                      Disconnect
                    </Button>
                  </div>
                ))}
              </div>
            );
          })
        )}
        {!providers.isLoading && connected.length === 0 ? (
          <EmptyState icon={<Cloud size={28} aria-hidden="true" />} title="No cloud models connected" description="Everything runs on this PC. Connect a provider above if you also want to use a cloud model." />
        ) : null}
      </Card>

      <Dialog
        open={adding !== null}
        onClose={close}
        title={adding ? `Connect ${adding.label}` : "Connect"}
        description={adding ? `Paste a key from ${adding.keyHelp}. It is checked, then stored in your computer's secure store.` : undefined}
        footer={
          <>
            <Button variant="ghost" onClick={close}>
              Cancel
            </Button>
            <Button variant="primary" disabled={!canSubmit} onClick={() => connect.mutate()}>
              {connect.isPending ? "Checking…" : "Connect"}
            </Button>
          </>
        }
      >
        <form
          className="flex flex-col gap-3"
          onSubmit={(e) => {
            e.preventDefault();
            if (canSubmit) connect.mutate();
          }}
        >
          {needsBase ? (
            <>
              <label htmlFor="cloud-label" className="text-[13px] text-text-secondary">
                Name
              </label>
              <input id="cloud-label" value={label} onChange={(e) => setLabel(e.target.value)} placeholder="My provider" className={inputClass} />
              <label htmlFor="cloud-base" className="text-[13px] text-text-secondary">
                Address
              </label>
              <input id="cloud-base" value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="https://api.example.com/v1" className={inputClass} />
            </>
          ) : null}
          <label htmlFor="cloud-key" className="text-[13px] text-text-secondary">
            API key
          </label>
          <input id="cloud-key" type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} className={inputClass} />
          {error ? <ErrorState message={error.message} details={error.details} /> : null}
        </form>
      </Dialog>
    </div>
  );
}
