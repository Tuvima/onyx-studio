import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { adoptModels, pickFolder, scanExisting, scanModelsFolder } from "../../lib/api";
import type { ModelFolderFound } from "../../lib/api";
import { Button, formatBytes, toShownError } from "../../components";

/**
 * P29: "Found 2 models in E:\Onyx Models · Add them". The packs stay where they are (no copying, no moving).
 * Also lets the person point at a folder of their own.
 */
export function FoundModels({ part }: { part?: "found" | "chooser" } = {}) {
  const qc = useQueryClient();
  const found = useQuery({ queryKey: ["scan-existing"], queryFn: () => scanExisting(), staleTime: Infinity, retry: false });
  const [extra, setExtra] = useState<ModelFolderFound[]>([]);
  const [added, setAdded] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // "found": only what the scan found (top of the list); "chooser": only "Use models from another folder" and what it found.
  const folders = [...(part === "chooser" ? [] : (found.data?.modelFolders ?? [])), ...extra].filter((f) => !added.includes(f.folder));
  if (part === "found" && folders.length === 0) return null;

  async function add(f: ModelFolderFound) {
    setBusy(true);
    setError(null);
    try {
      await adoptModels(f.folder, f.models.map((m) => m.id));
      setAdded((a) => [...a, f.folder]);
      void qc.invalidateQueries({ queryKey: ["local-models"] });
      void qc.invalidateQueries({ queryKey: ["fit"] });
    } catch (e) {
      setError(toShownError(e).message);
    } finally {
      setBusy(false);
    }
  }

  async function choose() {
    setError(null);
    try {
      const picked = await pickFolder("");
      if (!picked) return;
      const models = await scanModelsFolder(picked);
      if (models.length === 0) setError("No model files (.basalt) were found in that folder.");
      else setExtra((e) => [...e, { folder: picked, models }]);
    } catch (e) {
      setError(toShownError(e).message);
    }
  }

  return (
    <div className="flex flex-col gap-2 px-4 pb-2">
      {folders.map((f) => (
        <div key={f.folder} role="status" className="flex flex-col gap-1.5 rounded-lg bg-stone-900 p-3">
          <span className="text-stone-50">
            Found {f.models.length} {f.models.length === 1 ? "model" : "models"} in <span className="break-all">{f.folder}</span>
          </span>
          <ul className="m-0 list-none p-0 text-xs text-text-secondary">
            {f.models.map((m) => (
              <li key={m.id}>
                {m.name} · {formatBytes(m.size)}
                {m.catalogId ? " · matches the catalog" : " · will be listed as Added by me"}
              </li>
            ))}
          </ul>
          <span className="text-xs text-text-secondary">They stay where they are. Onyx Studio never moves, copies or deletes them by itself.</span>
          <div>
            <Button size="sm" variant="primary" disabled={busy} onClick={() => void add(f)}>
              Add them
            </Button>
          </div>
        </div>
      ))}
      {part === "found" ? null : (
        <div>
          <Button size="sm" variant="ghost" onClick={() => void choose()}>
            Use models from another folder
          </Button>
        </div>
      )}
      {error ? <p role="alert" className="m-0 text-error">{error}</p> : null}
    </div>
  );
}
