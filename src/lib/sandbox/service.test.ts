import { beforeEach, describe, expect, it, vi } from "vitest";

const submit = vi.fn(async () => {});
const files = vi.fn(async () => [{ path: "a.csv", dataBase64: btoa("x,y") }]);
vi.mock("../api", () => ({
  onSandboxRun: vi.fn(async () => () => {}),
  sandboxInputFiles: (...a: unknown[]) => (files as (...x: unknown[]) => unknown)(...a),
  submitSandboxResult: (...a: unknown[]) => (submit as (...x: unknown[]) => unknown)(...a),
}));

import { getRunOutputs, handleSandboxRequest, markApproved } from "./service";
import type { WorkerLike } from "./host";

const worker = (): WorkerLike => {
  const w: WorkerLike = {
    onmessage: null,
    onerror: null,
    terminate: () => {},
    postMessage: (m) => {
      w.onmessage?.({ data: { type: "started" } });
      w.onmessage?.({ data: { type: "result", result: { stdout: `got ${m.files.length} file(s)\n`, stderr: "", error: null, images: ["UE5H"], files: [{ name: "out.txt", data: new Uint8Array([1]) }] } } });
    },
  };
  return w;
};

const req = { chatId: "c", callId: "k", code: "print(1)", hasFolder: true };

describe("running approved Python on this screen", () => {
  beforeEach(() => {
    submit.mockClear();
    files.mockClear();
  });

  it("ignores a request this screen didn't approve (another screen runs it)", async () => {
    expect(await handleSandboxRequest(req, { spawn: worker })).toBe(false);
    expect(submit).not.toHaveBeenCalled();
  });

  it("runs an approved one once, copies the folder in, and offers outputs here, not on disk", async () => {
    markApproved("c", "k");
    expect(await handleSandboxRequest(req, { spawn: worker })).toBe(true);
    expect(files).toHaveBeenCalledWith("c", "k");
    expect(submit).toHaveBeenCalledWith("c", "k", expect.objectContaining({ stdout: "got 1 file(s)\n", error: null, outputFiles: ["out.txt"], images: [{ name: "figure-1.png", dataBase64: "UE5H" }] }));
    expect(getRunOutputs("k")?.files.map((f) => f.name)).toEqual(["out.txt"]);
    // The same request again is not run twice.
    expect(await handleSandboxRequest(req, { spawn: worker })).toBe(false);
  });
});
