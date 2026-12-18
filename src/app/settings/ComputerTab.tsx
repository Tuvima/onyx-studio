import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { getHardwareReport, getLocations, getRole, getServerLog, openLogsFolder } from "../../lib/api";
import type { Role } from "../../lib/api";
import { Badge, Button, Card, Dialog, ErrorState, toShownError } from "../../components";
import { BasaltUpdateBanner } from "../dashboard/BasaltUpdate";
import { MoveModelsDialog } from "./MoveModelsDialog";

const ROLE_TEXT: Record<Role, { name: string; text: string }> = {
  host: { name: "Host", text: "This PC runs the AI, and can share it with your other devices." },
  "limited-host": { name: "Host (limited)", text: "This PC can run smaller models. Bigger ones may be slow or won't start." },
  client: { name: "Client", text: "This device uses an AI that runs on another PC, or a cloud model." },
};

function LocationRow({ title, path, action }: { title: string; path: string; action?: React.ReactNode }) {
  return (
    <div className="flex flex-wrap items-center gap-3 border-t border-stone-850 pt-3 first:border-0 first:pt-0">
      <div className="flex min-w-[220px] flex-1 flex-col gap-0.5">
        <span className="font-semibold text-stone-50">{title}</span>
        <span className="break-all text-text-secondary">{path || "…"}</span>
      </div>
      {action}
    </div>
  );
}

export function ComputerTab() {
  const role = useQuery({ queryKey: ["role"], queryFn: getRole });
  const report = useQuery({ queryKey: ["hardware-report"], queryFn: () => getHardwareReport(), staleTime: 60_000 });
  const locations = useQuery({ queryKey: ["locations"], queryFn: getLocations });
  const [moving, setMoving] = useState(false);
  const [logsOpen, setLogsOpen] = useState(false);
  const logs = useQuery({ queryKey: ["server-log"], queryFn: () => getServerLog(200), enabled: logsOpen, staleTime: 0 });
  const r = role.data ? ROLE_TEXT[role.data] : null;
  const loc = locations.data;

  return (
    <div className="flex max-w-3xl flex-col gap-5">
      <Card title="This computer's job">
        {role.error ? <ErrorState message={toShownError(role.error).message} fixLabel="Try again" onFix={() => void role.refetch()} /> : null}
        {r ? (
          <>
            <p className="m-0 flex items-center gap-2 text-stone-50">
              <Badge tone={role.data === "client" ? "neutral" : "ember"}>{r.name}</Badge>
              {r.text}
            </p>
            {report.data?.roleReason ? <p className="m-0 text-text-secondary">{report.data.roleReason}</p> : null}
          </>
        ) : (
          <p className="m-0 text-text-secondary" aria-busy="true">Checking…</p>
        )}
      </Card>

      <Card title="Where things are kept">
        {locations.error ? <ErrorState message={toShownError(locations.error).message} details={toShownError(locations.error).details} fixLabel="Try again" onFix={() => void locations.refetch()} /> : null}
        <LocationRow title="Onyx Studio's own files" path={loc?.app ?? ""} />
        <LocationRow title="Basalt (the AI engine)" path={loc?.basalt ?? ""} />
        <LocationRow
          title="Models"
          path={loc?.models ?? ""}
          action={
            <Button variant="ghost" disabled={!loc} onClick={() => setMoving(true)}>
              Move models folder
            </Button>
          }
        />
      </Card>

      <Card title="Basalt engine" description="The program that runs your AI. New versions bring speed and fixes, and a bad one never replaces a working one.">
        <BasaltUpdateBanner always />
      </Card>

      <Card title="Logs" description="If something isn't working, the last lines of the AI engine's log often say why.">
        <div className="flex flex-wrap gap-2.5">
          <Button variant="ghost" onClick={() => setLogsOpen(true)}>
            Show recent lines
          </Button>
          <Button variant="ghost" onClick={() => void openLogsFolder().catch(() => setLogsOpen(true))}>
            Open logs folder
          </Button>
        </div>
      </Card>

      <MoveModelsDialog open={moving} onClose={() => setMoving(false)} current={loc?.models ?? ""} />
      <Dialog
        open={logsOpen}
        onClose={() => setLogsOpen(false)}
        title="Logs"
        description="The last 200 lines from the AI engine."
        footer={
          <>
            <Button variant="ghost" onClick={() => void logs.refetch()}>
              Refresh
            </Button>
            <Button variant="primary" onClick={() => setLogsOpen(false)}>
              Close
            </Button>
          </>
        }
      >
        {logs.error ? (
          <ErrorState message={toShownError(logs.error).message} details={toShownError(logs.error).details} fixLabel="Try again" onFix={() => void logs.refetch()} />
        ) : logs.isLoading ? (
          <p className="m-0 text-text-secondary" aria-busy="true">Loading…</p>
        ) : (logs.data ?? []).length === 0 ? (
          <p className="m-0 text-text-secondary">Nothing has been logged yet. Start the AI and its messages will appear here.</p>
        ) : (
          <pre aria-label="Log lines" className="m-0 max-h-80 overflow-auto whitespace-pre-wrap rounded-lg bg-stone-950 p-3 text-xs text-stone-200">
            {(logs.data ?? []).join("\n")}
          </pre>
        )}
      </Dialog>
    </div>
  );
}
