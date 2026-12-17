import { describe, expect, it } from "vitest";
import {
  getFfmpegStatus,
  getHardwareReport,
  getInstallStatus,
  installBasalt,
  listDrives,
  onProgress,
  runDoctor,
} from "./index";

describe("Onyx API browser mocks (reference machine)", () => {
  it("reports the RTX 5080 as a host with a memory warning", async () => {
    const r = await getHardwareReport();
    expect(r.role).toBe("host");
    expect(r.gpus[0].computeCap).toBe("12.0");
    expect(r.checks.map((c) => c.id)).toEqual(["gpu", "driver", "memory", "processor", "storage", "os"]);
    expect(r.checks.find((c) => c.id === "memory")?.status).toBe("warn");
  });

  it("lists drives, fastest first", async () => {
    const drives = await listDrives();
    expect(drives[0].speed).toBe("fastest");
  });

  it("returns an installed, healthy Basalt", async () => {
    expect((await getInstallStatus()).doctorOk).toBe(true);
    expect((await installBasalt()).ok).toBe(true);
    expect((await runDoctor()).cublasVersion).toBe("13.11.0");
  });

  it("reports FFmpeg and gives a no-op progress subscription", async () => {
    expect((await getFfmpegStatus()).available).toBe(true);
    const off = await onProgress(() => {});
    expect(typeof off).toBe("function");
    off();
  });
});
