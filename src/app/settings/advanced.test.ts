import { describe, expect, it } from "vitest";
import { defaultSettings } from "../../lib/api";
import {
  ADVANCED_ROWS,
  BUILT_IN_PRESETS,
  GUARD_RAILS,
  addUserPreset,
  applyPreset,
  configValue,
  isDirty,
  presetNameError,
  removeUserPreset,
  restoreUserPreset,
  showRow,
  splitSegments,
  withOverride,
} from "./advanced";

const config = { version: 2, models: [{ kv: "int8", "max-context": 131072, vision: "dynamic", "mmap-experts": true }], server: { port: 8080 } };

describe("advanced rows", () => {
  const row = (key: string) => ADVANCED_ROWS.find((r) => r.key === key)!;

  it("reads Basalt's own value when there is no override, and tags it recommended", () => {
    const s = showRow(row("kv"), {}, config);
    expect(s.options[s.selected].label).toBe("int8");
    expect(s.changed).toBe(false);
  });

  it("shows an override as changed and an unlisted value as its own option", () => {
    expect(showRow(row("kv"), { kv: "fp16" }, config)).toMatchObject({ changed: true });
    const odd = showRow(row("max-context"), {}, { models: [{ "max-context": 100000 }] });
    expect(odd.options[odd.selected].label).toBe("100,000");
  });

  it("has no selection when Basalt's config isn't written yet", () => {
    expect(showRow(row("kv"), {}, undefined).selected).toBe(-1);
    expect(configValue(config, "port")).toBe(8080);
  });

  it("sets and clears an override", () => {
    const a = withOverride(defaultSettings, "kv", "fp16");
    expect(a.advanced).toEqual({ kv: "fp16" });
    expect(isDirty(defaultSettings, a)).toBe(true);
    const b = withOverride(a, "kv", null, true);
    expect(b.advanced).toEqual({});
    expect(isDirty(defaultSettings, b)).toBe(false);
  });

  it("applies presets to simple and advanced, keeping saved presets", () => {
    const longest = BUILT_IN_PRESETS.find((p) => p.name === "Longest memory")!;
    const next = applyPreset({ ...defaultSettings, advanced: { kv: "fp16" } }, longest);
    expect(next.simple.conversationLength).toBe("longest");
    expect(next.advanced).toEqual({});
  });
});

describe("guard rail", () => {
  it("allows saving unless the settings won't run", () => {
    expect(GUARD_RAILS["fits-gpu"].canSave).toBe(true);
    expect(GUARD_RAILS["ram-help"].canSave).toBe(true);
    expect(GUARD_RAILS["wont-run"].canSave).toBe(false);
  });
});

describe("user presets", () => {
  const base = { ...defaultSettings, advanced: { kv: "fp16" } };

  it("creates a preset from the current values with a trimmed name, and round-trips through JSON", () => {
    const a = addUserPreset(base, "  Night mode ");
    expect(a.presets).toEqual([{ name: "Night mode", simple: base.simple, advanced: { kv: "fp16" } }]);
    expect(JSON.parse(JSON.stringify(a))).toEqual(a);
    expect(applyPreset(defaultSettings, a.presets[0]).advanced).toEqual({ kv: "fp16" });
  });

  it("checks names: 1-40 characters, unique, not built-in", () => {
    const a = addUserPreset(base, "Night mode");
    expect(presetNameError("", a.presets)).toBeTruthy();
    expect(presetNameError("   ", a.presets)).toBeTruthy();
    expect(presetNameError("x".repeat(41), a.presets)).toBeTruthy();
    expect(presetNameError("x".repeat(40), a.presets)).toBeNull();
    expect(presetNameError(" night MODE ", a.presets)).toMatch(/already/);
    expect(presetNameError("recommended", a.presets)).toMatch(/built-in/);
    expect(() => addUserPreset(a, "Night mode")).toThrow();
  });

  it("deletes and restores a preset in its old place; built-in names are not stored", () => {
    let s = addUserPreset(addUserPreset(base, "A"), "B");
    const b = s.presets[1];
    s = removeUserPreset(s, "A");
    expect(s.presets.map((p) => p.name)).toEqual(["B"]);
    const restored = restoreUserPreset(s, { ...b, name: "A" }, 0);
    expect(restored.presets.map((p) => p.name)).toEqual(["A", "B"]);
    expect(restoreUserPreset(restored, { ...b, name: "a" }, 0)).toBe(restored);
    expect(removeUserPreset(base, "Recommended")).toEqual(base);
  });
});

describe("memory split", () => {
  const split = { gpuModel: 12_966_319_260, ramModel: 8_566_565_376, conversation: 123_153_408, free: 3_976_888_164, sentence: "x" };

  it("makes four parts that add up to 100 percent, in GB with one decimal", () => {
    const parts = splitSegments(split);
    expect(parts.map((p) => p.key)).toEqual(["gpuModel", "ramModel", "conversation", "free"]);
    expect(parts.map((p) => p.gb)).toEqual(["13.0 GB", "8.6 GB", "0.1 GB", "4.0 GB"]);
    expect(parts.reduce((n, p) => n + p.percent, 0)).toBeCloseTo(100, 6);
    expect(splitSegments({ ...split, gpuModel: 0, ramModel: 0, conversation: 0, free: 0 }).every((p) => p.percent === 0)).toBe(true);
  });
});
