import { Button } from "../../components";
import { SetupShell, Title, type StepProps } from "./SetupShell";

/** Step 1: say what is about to happen, in plain words. */
export function WelcomeStep({ save, go }: StepProps) {
  return (
    <SetupShell
      step={1}
      footer={
        <>
          <span className="self-center text-text-secondary">You can close Onyx Studio at any step and carry on later.</span>
          <Button
            variant="primary"
            size="lg"
            onClick={async () => {
              await save({ step: 2 });
              go(2);
            }}
          >
            Get started
          </Button>
        </>
      }
    >
      <section className="flex min-w-0 flex-[999_1_560px] flex-col gap-6">
        <Title sub="Onyx Studio runs AI models on your own computer: private, with no account and nothing sent anywhere unless you choose a cloud AI.">
          Welcome to Onyx Studio
        </Title>
        <ul className="m-0 flex list-none flex-col gap-3 p-0 text-base leading-normal">
          <li>We&apos;ll check that this computer is ready.</li>
          <li>You&apos;ll pick where things are stored and what you&apos;d like to do.</li>
          <li>We&apos;ll set everything up and download a model that suits your computer.</li>
        </ul>
        <p className="m-0 text-text-secondary">It takes a few minutes, mostly the model download. Nothing is downloaded until you say so.</p>
      </section>
    </SetupShell>
  );
}
