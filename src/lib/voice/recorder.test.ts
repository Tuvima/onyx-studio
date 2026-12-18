import { afterEach, describe, expect, it, vi } from "vitest";
import * as api from "../api";
import { startRecording } from "./recorder";

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("P43: the microphone is on only while listening", () => {
  it("turns the microphone off again when listening can't start", async () => {
    const track = { stop: vi.fn() };
    const stream = { getTracks: () => [track] };
    vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: vi.fn(async () => stream) } });
    vi.stubGlobal("AudioContext", class {
      constructor() {
        throw new Error("no audio");
      }
    });
    const arm = vi.spyOn(api, "armMicrophone").mockResolvedValue();
    await expect(startRecording()).rejects.toThrow("no audio");
    expect(track.stop).toHaveBeenCalledTimes(1);
    expect(arm).toHaveBeenCalledTimes(1);
  });

  it("asks for sound only, and stops every track when done", async () => {
    const track = { stop: vi.fn() };
    const getUserMedia = vi.fn(async () => ({ getTracks: () => [track] }));
    vi.stubGlobal("navigator", { mediaDevices: { getUserMedia } });
    const node = { connect: vi.fn(), disconnect: vi.fn(), onaudioprocess: null as unknown };
    vi.stubGlobal("AudioContext", class {
      sampleRate = 16_000;
      destination = {};
      createMediaStreamSource() {
        return { connect: vi.fn(), disconnect: vi.fn() };
      }
      createScriptProcessor() {
        return node;
      }
      close() {
        return Promise.resolve();
      }
    });
    vi.spyOn(api, "armMicrophone").mockResolvedValue();
    const r = await startRecording();
    expect(getUserMedia).toHaveBeenCalledWith(expect.objectContaining({ video: false }));
    await r.stop();
    expect(track.stop).toHaveBeenCalledTimes(1);
  });
});
