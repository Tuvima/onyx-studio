import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronRight, Plug, Trash2 } from "lucide-react";
import { addMcpServer, checkMcpServer, confirmMcpServer, listMcpServers, previewMcpImport, removeMcpServer, setMcpEnabled, setMcpToolPolicy } from "../../lib/api";
import type { McpImportCandidate, McpKind, McpServer, NewMcpServer } from "../../lib/api";
import { Button, Card, ErrorState, cx, toShownError } from "../../components";
import { Note, SwitchRow, inputClass } from "./ui";

/** Characters that separate arguments: exactly the list the PC uses (`is_space` in crates/core/src/mcp.rs). */
const SPACE = /[\t\n\v\f\r \u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000\ufeff]/;

/**
 * Splits a line like `npx -y pkg "D:\My Notes"` into the program and its arguments, by the Windows rule
 * (CommandLineToArgvW): quotes keep spaces together, `\"` is a quote inside an argument, and backslashes count
 * as escapes only right before a quote. So `D:\Notes` stays as typed.
 */
export function splitCommandLine(line: string): { command: string; args: string[] } {
  const c = Array.from(line);
  const parts: string[] = [];
  let i = 0;
  while (i < c.length) {
    while (i < c.length && SPACE.test(c[i])) i++;
    if (i >= c.length) break;
    let cur = "";
    let quoted = false;
    while (i < c.length) {
      if (c[i] === "\\") {
        let n = 0;
        while (c[i] === "\\") {
          n++;
          i++;
        }
        if (c[i] === '"') {
          cur += "\\".repeat(Math.floor(n / 2));
          if (n % 2 === 1) {
            cur += '"';
            i++;
          }
        } else cur += "\\".repeat(n);
      } else if (c[i] === '"') {
        quoted = !quoted;
        i++;
      } else if (!quoted && SPACE.test(c[i])) break;
      else cur += c[i++];
    }
    parts.push(cur);
  }
  return { command: parts[0] ?? "", args: parts.slice(1) };
}

/**
 * The line shown before a command is saved. It is exactly what the PC writes (`command_line` in
 * crates/core/src/mcp.rs) and reads back with `splitCommandLine` into the same arguments: an argument that is
 * empty or has a space or a quote goes in quotes, a quote inside it becomes `\"`, and backslashes are doubled only
 * right before a quote or the closing quote.
 */
export function commandLineOf(command: string, args: string[]): string {
  const q = (s: string) => {
    if (s !== "" && !s.includes('"') && !SPACE.test(s)) return s;
    let out = '"';
    let slashes = 0;
    for (const ch of s) {
      if (ch === "\\") slashes++;
      else if (ch === '"') {
        out += "\\".repeat(slashes * 2 + 1) + '"';
        slashes = 0;
      } else {
        out += "\\".repeat(slashes) + ch;
        slashes = 0;
      }
    }
    return out + "\\".repeat(slashes * 2) + '"';
  };
  return [command, ...args].map(q).join(" ");
}

/**
 * What is confirmed before a command is saved: the command line, then the names of the secret settings (their
 * values stay hidden). Exactly what the PC writes (`confirmation_line` in crates/core/src/mcp.rs).
 */
export function confirmationLineOf(command: string, args: string[], envNames: string[]): string {
  const names = envNames.filter((n, i) => envNames.indexOf(n) === i);
  const line = commandLineOf(command, args);
  return names.length === 0 ? line : `${line}\nSettings: ${names.map((n) => `${n}=… (hidden)`).join(", ")}`;
}

/** Setting names that can change which programs run or load (the PC refuses them unless the warning is ticked). */
export function isRiskyEnvName(name: string): boolean {
  const u = name.toUpperCase();
  return ["PATH", "PATHEXT", "NODE_OPTIONS", "LD_PRELOAD", "LD_LIBRARY_PATH", "PYTHONPATH", "PYTHONSTARTUP", "COMSPEC"].includes(u) || u.startsWith("DYLD_");
}

/** A key or token in an address is saved in a plain file (the PC makes the same check, `url_warning`). */
export function urlWarning(url: string): string | null {
  let u: URL;
  try {
    u = new URL(url.trim());
  } catch {
    return null;
  }
  for (const k of u.searchParams.keys()) {
    const l = k.toLowerCase();
    if (l.includes("key") || l.includes("token") || l.includes("secret") || l.includes("passw") || ["auth", "authorization", "sig", "signature", "pwd", "sid"].includes(l)) {
      return `The address has "${k.slice(0, 40)}" in it. A key in an address is saved in a plain file and can show up in logs. Use the access token box if the service allows it.`;
    }
  }
  return null;
}

function parseEnv(text: string): { name: string; value: string }[] {
  return text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean)
    .map((l) => {
      const at = l.indexOf("=");
      return at < 0 ? { name: l, value: "" } : { name: l.slice(0, at).trim(), value: l.slice(at + 1) };
    });
}

const STATUS: Record<McpServer["status"], string> = {
  "not-checked": "Not checked yet",
  ready: "Ready",
  running: "Running now",
  error: "Problem",
  changed: "Changed outside Onyx Studio",
};

/** Settings > Tools > Connections: programs and services that give the AI more tools. Added by you, started only when a chat uses them. */
export function McpConnections() {
  const qc = useQueryClient();
  const servers = useQuery({ queryKey: ["mcp-servers"], queryFn: listMcpServers });
  const refresh = () => qc.invalidateQueries({ queryKey: ["mcp-servers"] });
  const [adding, setAdding] = useState(false);
  const [importing, setImporting] = useState(false);

  const act = useMutation({
    mutationFn: (f: () => Promise<unknown>) => f(),
    onSuccess: () => void refresh(),
  });

  return (
    <Card title="Connections" description="Connect a program or an online service to give the AI more tools, like looking inside another app. A program on this PC starts only when a chat uses it, and every use asks you first (unless you choose otherwise for a tool).">
      {servers.error ? <ErrorState message={toShownError(servers.error).message} fixLabel="Try again" onFix={() => void servers.refetch()} /> : null}
      {servers.data?.length === 0 ? <p className="m-0 text-text-secondary">No connections yet.</p> : null}
      <ul className="m-0 flex list-none flex-col gap-3 p-0">
        {(servers.data ?? []).map((s) => (
          <ServerRow key={s.id} server={s} busy={act.isPending} run={(f) => act.mutate(f)} />
        ))}
      </ul>
      {act.error ? <ErrorState message={toShownError(act.error).message} /> : null}
      <div className="flex flex-wrap gap-2">
        <Button variant="secondary" onClick={() => { setAdding(!adding); setImporting(false); }} aria-expanded={adding}>
          <Plug size={16} aria-hidden="true" /> Add a connection
        </Button>
        <Button variant="ghost" onClick={() => { setImporting(!importing); setAdding(false); }} aria-expanded={importing}>
          Import from an mcp.json file
        </Button>
      </div>
      {adding ? <AddForm onAdded={() => { setAdding(false); void refresh(); }} /> : null}
      {importing ? <ImportForm onDone={() => { setImporting(false); void refresh(); }} /> : null}
    </Card>
  );
}

function ServerRow({ server: s, busy, run }: { server: McpServer; busy: boolean; run: (f: () => Promise<unknown>) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <li className="flex flex-col gap-2.5 rounded-lg bg-stone-950 p-3.5">
      <div className="flex flex-wrap items-center gap-2">
        <span className="min-w-0 flex-1 break-words font-semibold text-stone-50">{s.name}</span>
        <span className={cx("text-xs", s.status === "error" ? "text-ember-300" : "text-text-secondary")}>{STATUS[s.status]}</span>
      </div>
      {s.changedOutside ? (
        <>
          <Note tone="warn">{s.error ?? "This connection was changed outside Onyx Studio. Check it and turn it back on."}</Note>
          <span className="break-all whitespace-pre-line text-[13px] text-text-secondary">{s.kind === "stdio" ? "It would run: " : "Address: "}<code>{s.confirmLine ?? s.commandLine}</code></span>
          <Button size="sm" variant="primary" className="self-start" disabled={busy} onClick={() => run(() => confirmMcpServer(s.id, s.confirmLine ?? s.commandLine))}>
            I checked it. Turn it on
          </Button>
        </>
      ) : (
        <>
          <SwitchRow first title="On" description={s.kind === "stdio" ? "A program on this PC. It starts when a chat uses it." : "An online service."} checked={s.enabled} onChange={(v) => run(() => setMcpEnabled(s.id, v))} disabled={busy} />
          <span className="break-all whitespace-pre-line text-[13px] text-text-secondary">{s.kind === "stdio" ? "Runs: " : "Address: "}<code>{s.confirmLine ?? s.commandLine}</code></span>
        </>
      )}
      {s.warning ? <Note tone="warn">{s.warning}</Note> : null}
      {s.status === "error" && s.error ? <Note tone="warn">{s.error}</Note> : null}
      {s.toolsNote ? <Note>{s.toolsNote}</Note> : null}
      {s.tools.length === 0 && s.status !== "error" ? <Note>Press “Check connection” to see what it can do. This starts it once, then stops it.</Note> : null}
      {s.tools.length > 0 ? (
        <>
          <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="inline-flex min-h-8 cursor-pointer items-center gap-1.5 self-start border-0 bg-transparent p-0 text-[13px] text-text-secondary">
            <ChevronRight size={12} aria-hidden="true" className={cx("transition-transform", open && "rotate-90")} />
            {s.tools.length} {s.tools.length === 1 ? "tool" : "tools"}
          </button>
          {open ? (
            <ul className="m-0 flex list-none flex-col gap-2 p-0">
              {s.tools.map((t) => (
                <li key={t.name} className="flex flex-col gap-1 border-t border-stone-850 pt-2">
                  <span className="font-semibold text-stone-50">{t.name}</span>
                  {t.originalName ? <span className="text-[13px] text-text-secondary">Show details: the connection calls this tool <code>{t.originalName}</code>; unusual characters are replaced here.</span> : null}
                  {t.description ? <span className="text-[13px] text-text-secondary">{t.description}</span> : null}
                  <label className="flex items-center gap-2 text-[13px] text-stone-200">
                    <span>When the AI wants to use it:</span>
                    <select
                      aria-label={`${t.name}: when the AI wants to use it`}
                      className="min-h-9 rounded-lg border border-stone-800 bg-stone-900 px-2 text-stone-50"
                      value={t.allowWithoutAsking ? "allow" : "ask"}
                      disabled={busy}
                      onChange={(e) => {
                        const allow = e.target.value === "allow";
                        run(() => setMcpToolPolicy(s.id, t.name, allow));
                      }}
                    >
                      <option value="ask">Ask every time</option>
                      <option value="allow">Allow without asking</option>
                    </select>
                  </label>
                </li>
              ))}
            </ul>
          ) : null}
        </>
      ) : null}
      <div className="flex flex-wrap gap-2">
        <Button size="sm" variant="secondary" disabled={busy || !!s.changedOutside} onClick={() => run(() => checkMcpServer(s.id))}>
          Check connection
        </Button>
        <Button size="sm" variant="danger" disabled={busy} onClick={() => run(() => removeMcpServer(s.id))}>
          <Trash2 size={14} aria-hidden="true" /> Remove
        </Button>
      </div>
    </li>
  );
}

function AddForm({ onAdded }: { onAdded: () => void }) {
  const [kind, setKind] = useState<McpKind>("stdio");
  const [name, setName] = useState("");
  const [line, setLine] = useState("");
  const [env, setEnv] = useState("");
  const [url, setUrl] = useState("");
  const [token, setToken] = useState("");
  const [riskOk, setRiskOk] = useState(false);
  // The command is saved only after it has been shown and the person pressed the second button.
  const [shown, setShown] = useState<string | null>(null);
  const add = useMutation({
    mutationFn: (n: NewMcpServer) => addMcpServer(n),
    onSuccess: onAdded,
  });
  const { command, args } = splitCommandLine(line);
  const envVars = kind === "stdio" ? parseEnv(env) : [];
  const envNames = envVars.map((e) => e.name);
  const risky = envNames.filter(isRiskyEnvName);
  const addressWarning = kind === "http" ? urlWarning(url) : null;
  const ready = name.trim() !== "" && (kind === "stdio" ? command !== "" && (risky.length === 0 || riskOk) : url.trim() !== "");
  const confirmation = kind === "stdio" ? confirmationLineOf(command, args, envNames) : url.trim();

  function submit() {
    const n: NewMcpServer = kind === "stdio" ? { name, kind, command, args, env: envVars, url: "", token: null, confirmedCommand: confirmationLineOf(command, args, envNames), allowRiskyEnv: risky.length > 0 && riskOk } : { name, kind, command: "", args: [], env: [], url, token: token || null, confirmedCommand: "" };
    add.mutate(n);
  }

  return (
    <div className="flex flex-col gap-3 rounded-lg bg-stone-950 p-3.5">
      <div role="radiogroup" aria-label="Kind of connection" className="flex flex-wrap gap-2">
        {([["stdio", "A program on this PC"], ["http", "An online address"]] as const).map(([k, label]) => (
          <button key={k} type="button" role="radio" aria-checked={kind === k} onClick={() => { setKind(k); setShown(null); }} className={cx("min-h-10 cursor-pointer rounded-lg border px-4", kind === k ? "border-ember-500 bg-ember-500 font-semibold text-stone-950" : "border-stone-800 bg-transparent text-stone-200 hover:bg-stone-850")}>
            {label}
          </button>
        ))}
      </div>
      <label className="flex flex-col gap-1.5">
        <span className="font-semibold text-stone-50">Name</span>
        <input className={inputClass} value={name} onChange={(e) => { setName(e.target.value); setShown(null); }} placeholder="My notes" />
      </label>
      {kind === "stdio" ? (
        <>
          <label className="flex flex-col gap-1.5">
            <span className="font-semibold text-stone-50">Command</span>
            <input className={inputClass} value={line} onChange={(e) => { setLine(e.target.value); setShown(null); }} placeholder="npx -y @modelcontextprotocol/server-filesystem D:\Notes" />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="font-semibold text-stone-50">Secret settings (optional)</span>
            <span className="text-[13px] text-text-secondary">One per line, like NAME=value. They are kept in your computer’s secure store, never in a file.</span>
            <textarea className="min-h-16 w-full rounded-lg border border-stone-800 bg-stone-950 px-3.5 py-2 text-stone-50" value={env} onChange={(e) => { setEnv(e.target.value); setShown(null); setRiskOk(false); }} />
          </label>
          {risky.length > 0 ? (
            <div className="flex flex-col gap-2">
              <Note tone="warn">{risky.join(", ")} can change which programs run or load, so a connection could be made to run something else. Only keep it if you know why the program needs it.</Note>
              <label className="flex items-center gap-2 text-[13px] text-stone-200">
                <input type="checkbox" checked={riskOk} onChange={(e) => { setRiskOk(e.target.checked); setShown(null); }} />
                <span>I typed this myself and I understand the risk</span>
              </label>
            </div>
          ) : null}
        </>
      ) : (
        <>
          <label className="flex flex-col gap-1.5">
            <span className="font-semibold text-stone-50">Address</span>
            <input className={inputClass} value={url} onChange={(e) => { setUrl(e.target.value); setShown(null); }} placeholder="https://example.com/mcp" />
          </label>
          {addressWarning ? <Note tone="warn">{addressWarning}</Note> : null}
          <label className="flex flex-col gap-1.5">
            <span className="font-semibold text-stone-50">Access token (optional)</span>
            <input className={inputClass} type="password" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} />
            <span className="text-[13px] text-text-secondary">Kept in your computer’s secure store. Onyx Studio will contact this address, so only add services you trust.</span>
          </label>
        </>
      )}
      {shown === null ? (
        <Button className="self-start" variant="secondary" disabled={!ready} onClick={() => setShown(confirmation)}>
          Review before adding
        </Button>
      ) : (
        <>
          <Note tone="warn">{kind === "stdio" ? "This program will run on your PC whenever a chat uses this connection and you allow it:" : "Onyx Studio will send requests to this address when a chat uses it and you allow it:"} <code className="break-all whitespace-pre-line">{shown}</code></Note>
          <Button className="self-start" variant="primary" disabled={add.isPending} onClick={submit}>
            Add this connection
          </Button>
        </>
      )}
      {add.error ? <ErrorState message={toShownError(add.error).message} /> : null}
    </div>
  );
}

function ImportForm({ onDone }: { onDone: () => void }) {
  const [text, setText] = useState("");
  const [found, setFound] = useState<McpImportCandidate[] | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [added, setAdded] = useState<string[]>([]);
  const look = useMutation({
    mutationFn: () => previewMcpImport(text),
    onSuccess: (c) => { setFound(c); setError(null); },
    onError: setError,
  });
  const addOne = useMutation({
    mutationFn: (c: McpImportCandidate) =>
      addMcpServer({ name: c.name, kind: c.kind, command: c.command, args: c.args, env: c.env, url: c.url, token: c.token, confirmedCommand: c.kind === "stdio" ? (c.confirmLine ?? c.commandLine) : "" }).then(() => c.name),
    onSuccess: (n) => { const next = [...added, n]; setAdded(next); if (found && next.length === found.filter((c) => !c.problem).length) onDone(); },
    onError: setError,
  });
  return (
    <div className="flex flex-col gap-3 rounded-lg bg-stone-950 p-3.5">
      <label className="flex flex-col gap-1.5">
        <span className="font-semibold text-stone-50">Paste your mcp.json</span>
        <span className="text-[13px] text-text-secondary">Works with the files Claude Desktop and LM Studio use. Nothing is added or started until you press Add on a connection.</span>
        <textarea aria-label="Paste your mcp.json" className="min-h-32 w-full rounded-lg border border-stone-800 bg-stone-900 px-3.5 py-2 font-mono text-[13px] text-stone-50" value={text} onChange={(e) => { setText(e.target.value); setFound(null); }} />
      </label>
      <Button className="self-start" variant="secondary" disabled={text.trim() === "" || look.isPending} onClick={() => look.mutate()}>
        Look at it
      </Button>
      {error ? <ErrorState message={toShownError(error).message} /> : null}
      {found?.length === 0 ? <p className="m-0 text-text-secondary">No connections were found in that file.</p> : null}
      <ul className="m-0 flex list-none flex-col gap-2 p-0">
        {(found ?? []).map((c) => (
          <li key={c.name} className="flex flex-col gap-1.5 rounded-lg bg-stone-900 p-3">
            <span className="font-semibold text-stone-50">{c.name}</span>
            <span className="break-all text-[13px] text-text-secondary">{c.kind === "stdio" ? "Would run: " : "Would contact: "}<code>{c.commandLine}</code></span>
            {c.env.length > 0 ? <span className="text-[13px] text-text-secondary">Secret settings: {c.env.map((e) => e.name).join(", ")} (kept in the secure store){(c.riskyEnv ?? []).length > 0 ? `. ${(c.riskyEnv ?? []).join(", ")} can change which programs run, so it isn't imported.` : ""}</span> : null}
            {c.warning ? <Note tone="warn">{c.warning}</Note> : null}
            {c.problem ? <Note tone="warn">Can’t be added: {c.problem}</Note> : added.includes(c.name) ? <span className="text-ok">Added</span> : (
              <Button size="sm" className="self-start" variant="primary" disabled={addOne.isPending} aria-label={`Add ${c.name}`} onClick={() => addOne.mutate(c)}>
                Add
              </Button>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
