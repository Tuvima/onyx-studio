import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getAppInfo, getUpdateSettings, saveUpdateSettings } from "../../lib/api";
import { useUpdateCheck } from "../../lib/updates";
import { Button, Card } from "../../components";
import { SwitchRow } from "./ui";

/** Settings › General: updates for the app itself (P18). */
export function UpdatesCard() {
  const qc = useQueryClient();
  const info = useQuery({ queryKey: ["app-info"], queryFn: getAppInfo });
  const settings = useQuery({ queryKey: ["update-settings"], queryFn: getUpdateSettings });
  const check = useUpdateCheck();
  const save = useMutation({
    mutationFn: (autoCheck: boolean) => saveUpdateSettings({ autoCheck }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ["update-settings"] }),
  });

  const result = check.data;
  let note = "";
  if (check.isFetching) note = "Checking…";
  else if (result?.status === "available") note = `Onyx Studio ${result.version ?? ""} is available.`;
  else if (result?.status === "upToDate") note = "You're up to date.";
  else if (result?.status === "notSetUp") note = "Updates aren't set up in this build.";
  else if (result?.status === "error") note = result.message ?? "Couldn't check for updates. Try again later.";

  return (
    <Card>
      <SwitchRow
        first
        title="Check for app updates automatically"
        description={`Onyx Studio ${info.data?.version ?? ""} checks GitHub once a day and tells you when a new version is ready.`.replace("  ", " ")}
        checked={settings.data?.autoCheck ?? true}
        disabled={settings.isLoading || save.isPending}
        onChange={(v) => save.mutate(v)}
      />
      <div className="mt-3 flex items-center gap-3">
        <Button variant="secondary" size="sm" disabled={check.isFetching} onClick={() => void check.refetch()}>
          Check now
        </Button>
        {note ? (
          <span role="status" className="text-[13px] text-text-secondary">
            {note}
          </span>
        ) : null}
      </div>
    </Card>
  );
}
