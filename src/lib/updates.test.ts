import { describe, expect, it } from "vitest";
import { anyDownloadRunning, restartBlock, restartQuestion } from "./updates";
import type { DownloadItem } from "./api";

const item = (state: DownloadItem["state"]) => ({ state }) as DownloadItem;

describe("update restart rules", () => {
  it("restarts right away when nothing is running", () => {
    expect(restartBlock({ replyStreaming: false, modelDownloading: false })).toBeNull();
  });

  it("waits for a streaming reply", () => {
    expect(restartBlock({ replyStreaming: true, modelDownloading: false })).toBe("reply");
    expect(restartQuestion("reply")).toBe("Restart when the reply finishes?");
  });

  it("waits for a model download, and says so first", () => {
    expect(restartBlock({ replyStreaming: true, modelDownloading: true })).toBe("download");
    expect(restartQuestion("download")).toBe("Restart when the download finishes?");
  });

  it("counts only moving downloads", () => {
    expect(anyDownloadRunning([item("done"), item("paused"), item("failed")])).toBe(false);
    expect(anyDownloadRunning([item("done"), item("downloading")])).toBe(true);
    expect(anyDownloadRunning([item("verifying")])).toBe(true);
  });
});
