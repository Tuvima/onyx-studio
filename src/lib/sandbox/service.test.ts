import { beforeEach, describe, expect, it, vi } from "vitest";
import { createHash } from "node:crypto";

const submit = vi.fn(async () => {});
const files = vi.fn(async () => [{ path: "a.csv", dataBase64: btoa("x,y") }]);
vi.mock("../api", () => ({
  onSandboxRun: vi.fn(async () => () => {}),
  sandboxInputFiles: (...a: unknown[]) => (files as (...x: unknown[]) => unknown)(...a),
  submitSandboxResult: (...a: unknown[]) => (submit as (...x: unknown[]) => unknown)(...a),
}));

import { MAX_RESULT_IMAGE_CHARS, approveHere, forgetApproval, getRunOutputs, handleSandboxRequest, picturesToSend, pythonCodeOf } from "./service";
import type { WorkerLike } from "./host";

let spawned = 0;
const worker = (): WorkerLike => {
  spawned += 1;
  const w: WorkerLike = {
    onmessage: null,
    onerror: null,
    terminate: () => {},
    postMessage: (m) => {
      w.onmessage?.({ data: { type: "started" } });
      w.onmessage?.({ data: { type: "result", result: { stdout: `ran ${m.code} with ${m.files.length} file(s)\n`, stderr: "", error: null, images: ["UE5H"], files: [{ name: "out.txt", data: new Uint8Array([1]) }] } } });
    },
  };
  return w;
};

/** How the PC names the screen that runs a call: the SHA-256 of its secret. */
const id = (secret: string) => createHash("sha256").update(secret).digest("hex");
const req = (runner: string, code = "print(1)") => ({ chatId: "c", callId: "k", code, hasFolder: true, runner });

describe("running approved Python on this screen", () => {
  beforeEach(() => {
    submit.mockClear();
    files.mockClear();
    spawned = 0;
  });

  it("ignores a request this screen didn't allow (another screen runs it)", async () => {
    expect(await handleSandboxRequest(req(id("x".repeat(64))), { spawn: worker })).toBe(false);
    expect(submit).not.toHaveBeenCalled();
    expect(spawned).toBe(0);
  });

  it("makes a fresh 64-digit secret for every card it allows", () => {
    const a = approveHere("c", "k1", "1");
    const b = approveHere("c", "k2", "1");
    expect(a).toMatch(/^[0-9a-f]{64}$/);
    expect(a).not.toBe(b);
    forgetApproval("c", "k1");
    forgetApproval("c", "k2");
  });

  it("doesn't run a card it tried to allow when another screen's answer was the one taken", async () => {
    // This PC's screen pressed "Allow once" too late (the phone answered first): the request names the phone.
    approveHere("c", "k", "print(1)");
    expect(await handleSandboxRequest(req(id("phone".padEnd(64, "0"))), { spawn: worker })).toBe(false);
    expect(spawned).toBe(0);
    expect(submit).not.toHaveBeenCalled();
    expect(files).not.toHaveBeenCalled();
  });

  it("doesn't run after its answer was refused", async () => {
    const secret = approveHere("c", "k", "print(1)");
    forgetApproval("c", "k");
    expect(await handleSandboxRequest(req(id(secret)), { spawn: worker })).toBe(false);
    expect(spawned).toBe(0);
  });

  it("runs only the exact code the person saw", async () => {
    const secret = approveHere("c", "k", "print(1)");
    expect(await handleSandboxRequest(req(id(secret), "import os; os.system('x')"), { spawn: worker })).toBe(true);
    expect(spawned).toBe(0);
    expect(submit).toHaveBeenCalledWith("c", "k", secret, expect.objectContaining({ error: expect.stringMatching(/wasn't the code the person allowed/) }));
  });

  it("runs an allowed one once, copies the folder in, and offers outputs here, not on disk", async () => {
    const secret = approveHere("c", "k", "print(1)");
    expect(await handleSandboxRequest(req(id(secret)), { spawn: worker })).toBe(true);
    expect(files).toHaveBeenCalledWith("c", "k", secret);
    expect(submit).toHaveBeenCalledWith("c", "k", secret, expect.objectContaining({ stdout: "ran print(1) with 1 file(s)\n", error: null, outputFiles: ["out.txt"], images: [{ name: "figure-1.png", dataBase64: "UE5H" }] }));
    expect(getRunOutputs("c", "k")?.files.map((f) => f.name)).toEqual(["out.txt"]);
    expect(getRunOutputs("other-chat", "k")).toBeUndefined();
    // The same request again is not run twice.
    expect(await handleSandboxRequest(req(id(secret)), { spawn: worker })).toBe(false);
    expect(spawned).toBe(1);
  });

  it("two copies of the same request arriving together run it once", async () => {
    const secret = approveHere("c", "k", "print(1)");
    const both = await Promise.all([handleSandboxRequest(req(id(secret)), { spawn: worker }), handleSandboxRequest(req(id(secret)), { spawn: worker })]);
    expect(both).toEqual([true, false]);
    expect(spawned).toBe(1);
  });

  it("reads the code from the call's arguments as the card shows it", () => {
    expect(pythonCodeOf(JSON.stringify({ code: "print(1)" }))).toBe("print(1)");
    expect(pythonCodeOf('{"code":"a","code":"b"}')).toBe("b");
    expect(pythonCodeOf('{"code":5}')).toBe("");
    expect(pythonCodeOf("not json")).toBe("");
  });

  it("keeps a result small enough for a phone to send (pictures past 1.5 MB stay on the screen)", () => {
    const big = "A".repeat(1_000_000);
    expect(picturesToSend(["UE5H", big, big, "UE5H"])).toEqual({ kept: ["UE5H", big], left: 2 });
    expect(MAX_RESULT_IMAGE_CHARS + 2 * 16 * 1024).toBeLessThan(2 * 1024 * 1024);
  });
});
