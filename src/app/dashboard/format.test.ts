import { describe, expect, it } from "vitest";
import { aliasFrom, baseUrlFor, curlExample, formatContextShare, formatMib, formatRate, formatSeconds, formatTokensPerSecond, sharePercent, speedTestBlocker, vramSplit, wordsNote, wordsPerSecondNote } from "./format";

describe("dashboard formatting", () => {
  it("shows dashes before the first reply", () => {
    expect(formatTokensPerSecond(null)).toBe("—");
    expect(formatSeconds(null)).toBe("—");
    expect(formatRate(null)).toBe("—");
    expect(wordsPerSecondNote(null)).toBe("No reply yet");
  });

  it("rounds tokens per second and converts to words", () => {
    expect(formatTokensPerSecond(202.7)).toBe("203");
    expect(wordsPerSecondNote(202.7)).toBe("About 150 words a second");
  });

  it("shows the speed-up helper rate as a whole percentage", () => {
    expect(formatRate(216 / 349)).toBe("62%");
  });

  it("shows the share of conversation memory, with <1% for tiny use", () => {
    expect(formatContextShare(403, 131072)).toBe("<1%");
    expect(formatContextShare(0, 131072)).toBe("0%");
    expect(formatContextShare(65536, 131072)).toBe("50%");
    expect(formatContextShare(10, 0)).toBe("0%");
  });

  it("converts mebibytes to gigabytes for the card", () => {
    expect(formatMib(16303)).toBe("15.9 GB");
    expect(formatSeconds(0.126)).toBe("0.13 s");
  });

  it("splits graphics memory into used percent and free mebibytes", () => {
    expect(vramSplit({ vramUsedMib: 15125, vramTotalMib: 16303 })).toEqual({ usedPct: 93, freeMib: 1178 });
    expect(sharePercent(1, 0)).toBe(0);
  });

  it("builds the base URL and copyable curl example", () => {
    expect(baseUrlFor(null)).toBeNull();
    expect(baseUrlFor(8080)).toBe("http://127.0.0.1:8080/v1");
    const curl = curlExample("http://127.0.0.1:8080/v1", "qwen4");
    expect(curl).toContain("curl http://127.0.0.1:8080/v1/chat/completions");
    expect(curl).toContain('"model": "qwen4"');
  });

  it("takes the model alias from the Basalt config, else the running model", () => {
    expect(aliasFrom({ models: [{ alias: "qwen4" }] }, "other")).toBe("qwen4");
    expect(aliasFrom({ models: [] }, "running")).toBe("running");
    expect(aliasFrom(undefined, null)).toBeNull();
  });
});

describe("speed test wording", () => {
  it("rounds words a second to the nearest ten", () => {
    expect(wordsNote(152)).toBe("About 150 words a second");
    expect(wordsNote(3)).toBe("About 10 words a second");
  });

  it("gives a plain reason when the test can't run", () => {
    expect(speedTestBlocker("running", false)).toBeNull();
    expect(speedTestBlocker("stopped", false)).toMatch(/Start your AI/);
    expect(speedTestBlocker(undefined, false)).toMatch(/Start your AI/);
    expect(speedTestBlocker("asleep", false)).toMatch(/asleep/);
    expect(speedTestBlocker("running", true)).toMatch(/reply that is being written/);
  });
});
