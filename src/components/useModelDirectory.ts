import { useMemo } from "react";
import { useQueries, useQuery } from "@tanstack/react-query";
import { getCatalog, getServerStatus, listCloudModels, listLocalModels, listProviders } from "../lib/api";
import type { ModelRef, ProviderConnection } from "../lib/api";
import { findModel, shortId } from "../lib/catalogIds";

export interface ModelDescription {
  /** "Qwen4 35B", "Claude Sonnet". */
  name: string;
  /** "On this PC", "Anthropic". */
  where: string;
  /** Cloud models are paid and send data off this PC. */
  cloud: boolean;
}

const PROVIDER_NAMES: Record<string, string> = {
  openai: "OpenAI",
  anthropic: "Anthropic",
  gemini: "Google",
  openrouter: "OpenRouter",
};

/** Friendly provider name: "Anthropic", or the label the user gave a custom (compat) provider. */
export function providerName(id: string, connections: ProviderConnection[] = []): string {
  return PROVIDER_NAMES[id] ?? connections.find((c) => c.id === id)?.label ?? id.replace(/^compat:/, "Custom provider");
}

/** Turns a `ModelRef` into names a person can read. Shared by the sidebar, chat, projects and the picker. */
export function useModelDirectory() {
  const catalog = useQuery({ queryKey: ["catalog"], queryFn: getCatalog });
  const local = useQuery({ queryKey: ["local-models"], queryFn: listLocalModels });
  const server = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus });
  const providers = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const cloudQueries = useQueries({
    queries: (providers.data ?? []).map((p) => ({ queryKey: ["cloud-models", p.id], queryFn: () => listCloudModels(p.id) })),
  });
  const cloudModels = cloudQueries.flatMap((q) => q.data ?? []);
  const cloudKey = cloudModels.map((m) => `${m.provider}/${m.id}`).join("|");

  return useMemo(() => {
    const connections = providers.data ?? [];
    const catalogModels = catalog.data ?? [];
    function describe(ref: ModelRef | null | undefined): ModelDescription {
      if (!ref || ref.provider === "local") {
        const key = ref?.model ?? "";
        const alias = key || server.data?.model || "";
        // Nothing running and no model named: the only model on this PC is the one that will run.
        const only = !alias && (local.data ?? []).length === 1 ? (local.data ?? [])[0] : undefined;
        const lower = alias.toLowerCase();
        const byId = key ? findModel(catalogModels, key) : undefined;
        const file = (local.data ?? []).find((m) => m.id === key || m.file === key || (!!m.catalogId && (m.catalogId === key || m.catalogId === byId?.id)));
        // Community ids are `owner/repo`; older saved chats hold only the repository name (matched only when unambiguous).
        const entry =
          byId ??
          (file?.catalogId ? findModel(catalogModels, file.catalogId) : undefined) ??
          (only?.catalogId ? findModel(catalogModels, only.catalogId) : undefined) ??
          catalogModels.find((m) => lower !== "" && shortId(m.id).toLowerCase().startsWith(lower));
        return { name: entry?.name ?? (alias || only?.name || only?.file.replace(/\.basalt$/i, "") || "Choose a model"), where: "On this PC", cloud: false };
      }
      const found = cloudModels.find((m) => m.provider === ref.provider && m.id === ref.model);
      return { name: found?.name ?? ref.model, where: providerName(ref.provider, connections), cloud: true };
    }
    return { describe, catalog: catalogModels, connections, loading: catalog.isLoading || providers.isLoading };
    // cloudKey stands in for cloudModels' contents
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [catalog.data, catalog.isLoading, local.data, server.data, providers.data, providers.isLoading, cloudKey]);
}
