import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Switch } from "../../components";
import { getOnyxCommand, getServerAutostart, setOnyxCommand, setServerAutostart } from "../../lib/api";
import type { OsSwitch } from "../../lib/api";

const row = "flex flex-wrap items-center gap-4 border-b border-stone-850 px-5 py-3.5";
const text = "flex min-w-[220px] flex-[1_1_260px] flex-col gap-0.5";

function OsRow({ title, description, queryKey, load, save, alsoRefresh }: { title: string; description: string; queryKey: string; load: () => Promise<OsSwitch>; save: (on: boolean) => Promise<OsSwitch>; alsoRefresh?: string }) {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: [queryKey], queryFn: load });
  const m = useMutation({
    mutationFn: (on: boolean) => save(on),
    onSuccess: (next) => {
      qc.setQueryData([queryKey], next);
      // A switch that turns another one off: that screen reads the new value.
      if (alsoRefresh) void qc.invalidateQueries({ queryKey: [alsoRefresh] });
    },
  });
  if (!q.data) return null;
  const builtIn = q.data.builtIn === true;
  const note = m.error ? (m.error as { message?: string }).message : q.data.supported && !builtIn ? null : q.data.note;
  return (
    <div className={row}>
      <div className={text}>
        <span className="font-semibold text-stone-50">{title}</span>
        <span className="leading-snug text-text-secondary">{description}</span>
        {note ? (
          <span role="status" className="leading-snug text-ember-300">
            {note}
          </span>
        ) : null}
      </div>
      {builtIn ? null : <Switch label={title} checked={q.data.enabled} disabled={!q.data.supported || m.isPending} onChange={(on) => m.mutate(on)} />}
    </div>
  );
}

/** Settings > General > Advanced, on a PC that hosts: run with no window at sign-in, and the onyx command. */
export function ServerModeAdvanced() {
  return (
    <>
      <OsRow
        title="Start at sign-in without a window"
        description="Onyx Studio starts in the background when you sign in to this computer, shares with your paired devices and has no window or tray icon. Manage it from a paired device, or with the onyx command. Turning this on turns off “Start with the computer” in the Power settings, and the other way round. No administrator rights needed."
        queryKey="server-autostart"
        alsoRefresh="power-settings"
        load={getServerAutostart}
        save={setServerAutostart}
      />
      <OsRow
        title="Add the onyx command"
        description="Lets you type onyx in a terminal (onyx status, onyx models list, onyx chat). Only for you, and only if you turn it on. A new terminal window picks it up."
        queryKey="onyx-command"
        load={getOnyxCommand}
        save={setOnyxCommand}
      />
    </>
  );
}
