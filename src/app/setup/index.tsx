import { useCallback, useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Progress } from "../../components";
import { CheckPcStep } from "./CheckPcStep";
import { GoalsStep } from "./GoalsStep";
import { InstallStep } from "./InstallStep";
import { LocationsStep } from "./LocationsStep";
import { ModelStep } from "./ModelStep";
import { WelcomeStep } from "./WelcomeStep";
import { SETUP_STATE_KEY } from "./useNeedsSetup";
import { getSetupState, saveSetupState, type SetupState } from "./setupApi";

export { useNeedsSetup } from "./useNeedsSetup";

/** The first-launch wizard (route `/setup`). Remembers its step, so closing and reopening resumes. */
export function SetupRoute() {
  const qc = useQueryClient();
  const saved = useQuery({ queryKey: SETUP_STATE_KEY, queryFn: getSetupState, staleTime: Infinity });
  const [step, setStep] = useState<number | null>(null);

  useEffect(() => {
    if (step === null && saved.data) setStep(Math.min(Math.max(saved.data.step, 1), 6));
  }, [saved.data, step]);

  const save = useCallback(
    async (change: Partial<SetupState>) => {
      const next = await saveSetupState(change);
      qc.setQueryData(SETUP_STATE_KEY, next);
    },
    [qc],
  );

  const go = useCallback(
    (n: number) => {
      setStep(n);
      void save({ step: n });
    },
    [save],
  );

  if (!saved.data || step === null) {
    return (
      <div className="flex min-h-dvh items-center justify-center bg-stone-950 p-10">
        <div className="w-64">
          <Progress label="Getting ready" />
        </div>
      </div>
    );
  }

  const props = { state: saved.data, save, go };
  switch (step) {
    case 1:
      return <WelcomeStep {...props} />;
    case 2:
      return <CheckPcStep {...props} />;
    case 3:
      return <LocationsStep {...props} />;
    case 4:
      return <GoalsStep {...props} />;
    case 5:
      return <ModelStep {...props} />;
    default:
      return <InstallStep {...props} />;
  }
}
