import { useCallback, useEffect, useState, type ReactNode } from "react";
import { getTrustedSites, loadTrustedSites, openExternalUrl, trustSite } from "../lib/api";
import { Button } from "./Button";
import { Dialog } from "./Dialog";
import { decideLink } from "./links";

interface Pending {
  url: string;
  host: string;
}

/**
 * Every link that leaves the app goes through this. `openLink(url)` asks "Open this page in your browser?" with the
 * full address and a "Don't ask again for <site>" box, unless the person already said so for that site. Render
 * `dialog` once in the screen that uses it.
 */
export function useLinkPrompt(): { openLink: (url: string) => void; dialog: ReactNode } {
  const [pending, setPending] = useState<Pending | null>(null);
  const [remember, setRemember] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // The saved "Don't ask again" sites come from the app's settings; read them once when the screen starts.
  useEffect(() => {
    void loadTrustedSites().catch(() => undefined);
  }, []);

  const open = useCallback(async (url: string) => {
    try {
      await openExternalUrl(url);
      setPending(null);
    } catch (e) {
      setError((e as { message?: string })?.message ?? "The page couldn't be opened.");
    }
  }, []);

  const openLink = useCallback(
    (raw: string) => {
      const d = decideLink(raw, getTrustedSites());
      if (d.action === "refuse") return;
      if (d.action === "open") {
        void open(d.url);
        return;
      }
      setRemember(false);
      setError(null);
      setPending({ url: d.url, host: d.host });
    },
    [open],
  );

  const dialog = pending ? (
    <Dialog
      open
      onClose={() => setPending(null)}
      title="Open this page in your browser?"
      description="This leaves Onyx Studio. The page is not part of the app."
      footer={
        <>
          <Button variant="ghost" onClick={() => setPending(null)}>
            Cancel
          </Button>
          <Button
            variant="primary"
            onClick={() => {
              if (remember) void trustSite(pending.host).catch(() => undefined);
              void open(pending.url);
            }}
          >
            Open page
          </Button>
        </>
      }
    >
      <p data-testid="link-address" className="m-0 max-h-32 overflow-auto break-all rounded-lg bg-stone-950 p-3 text-[13px] text-stone-200">
        {pending.url}
      </p>
      <label className="flex min-h-9 cursor-pointer items-center gap-2.5 text-stone-200">
        <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} className="size-4 accent-ember-500" />
        Don&apos;t ask again for {pending.host}
      </label>
      {error ? (
        <p role="alert" className="m-0 text-error">
          {error}
        </p>
      ) : null}
    </Dialog>
  ) : null;

  return { openLink, dialog };
}
