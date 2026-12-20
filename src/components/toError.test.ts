import { describe, expect, it } from "vitest";
import { toShownError } from "./toError";

describe("toShownError", () => {
  it("keeps the code, the engine's words and the biggest programs of a refusal", () => {
    const shown = toShownError({
      code: "low-memory",
      message: "Your PC is low on memory.",
      fix: "Only 1.4 GB of memory is free.",
      details: "RAM low (1441 MiB free < 2048 MiB guard): request stopped",
      programs: [{ name: "msedge", gb: 4.1 }, { name: 3, gb: "x" }],
    });
    expect(shown).toEqual({
      message: "Your PC is low on memory.",
      fix: "Only 1.4 GB of memory is free.",
      details: "Error code: low-memory",
      code: "low-memory",
      engineText: "RAM low (1441 MiB free < 2048 MiB guard): request stopped",
      programs: [{ name: "msedge", gb: 4.1 }],
    });
  });

  it("reads older errors without the new fields", () => {
    const shown = toShownError({ code: "server", message: "Your AI isn't running.", fix: null });
    expect(shown.details).toBe("Error code: server");
    expect(shown.engineText).toBeNull();
    expect(shown.programs).toBeNull();
    expect(toShownError("plain")).toEqual({ message: "plain", fix: null, details: null });
  });
});
