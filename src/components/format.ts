const GB = 1_000_000_000;

/** "14.4 GB", "4.2 MB" (decimal units, as the mockups show). */
export function formatBytes(bytes: number): string {
  if (bytes >= 1000 * GB) return `${(bytes / (1000 * GB)).toFixed(1)} TB`;
  if (bytes >= GB) return `${(bytes / GB).toFixed(1)} GB`;
  if (bytes >= 1_000_000) return `${(bytes / 1_000_000).toFixed(1)} MB`;
  if (bytes >= 1000) return `${Math.round(bytes / 1000)} KB`;
  return `${bytes} B`;
}

/** "Today", "Yesterday", a weekday within the last week, else "Dec 2". */
export function formatWhen(iso: string, now: Date = new Date()): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const startOf = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((startOf(now) - startOf(d)) / 86_400_000);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  if (days < 7) return d.toLocaleDateString("en-US", { weekday: "long" });
  return d.toLocaleDateString("en-US", { month: "short", day: "numeric" });
}

/** "42.5 MB/s" (decimal units, like the sizes). Empty when the speed isn't known yet. */
export function formatSpeed(bytesPerSec: number): string {
  if (!(bytesPerSec > 0)) return "";
  const mb = bytesPerSec / 1_000_000;
  return `${mb >= 100 ? Math.round(mb) : mb.toFixed(1)} MB/s`;
}

/** "about 12 minutes", "less than a minute", "about 1 h 5 min". Null when unknown. */
export function formatEta(secs: number | null | undefined): string | null {
  if (secs == null || !isFinite(secs)) return null;
  if (secs < 60) return "less than a minute";
  const m = Math.round(secs / 60);
  if (m < 60) return `about ${m} ${m === 1 ? "minute" : "minutes"}`;
  return `about ${Math.floor(m / 60)} h ${m % 60} min`;
}

/** The details line of a download, from the numbers the core sends. */
export interface DownloadLike {
  doneBytes: number;
  totalSize: number;
  speedBps: number;
  etaSecs: number | null;
  fileIndex: number;
  fileCount: number;
  state: string;
}

/**
 * "12.3 of 20.1 GB · 42.5 MB/s · about 4 minutes left · file 2 of 3". Parts that are not known yet are left out
 * (no speed while it is checking a file or just starting).
 */
export function downloadDetails(d: DownloadLike): string {
  const gb = (n: number) => (n / 1_000_000_000).toFixed(1);
  const big = d.totalSize >= 1_000_000_000;
  const sizes = big ? `${gb(d.doneBytes)} of ${gb(d.totalSize)} GB` : `${formatBytes(d.doneBytes)} of ${formatBytes(d.totalSize)}`;
  const parts = [sizes];
  if (d.state === "verifying") {
    parts.push("checking the file is complete");
  } else if (d.state === "paused") {
    parts.push("paused");
  } else if (d.state === "queued") {
    parts.push("waiting to start");
  } else {
    const speed = formatSpeed(d.speedBps);
    if (speed) parts.push(speed);
    const eta = formatEta(d.etaSecs);
    if (eta && speed) parts.push(`${eta} left`);
  }
  if (d.fileCount > 1 && d.fileIndex > 0) parts.push(`file ${d.fileIndex} of ${d.fileCount}`);
  return parts.join(" · ");
}
