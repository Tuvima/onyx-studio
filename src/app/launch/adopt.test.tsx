import { beforeEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { EngineBanner } from "./EngineBanner";
import { FoundModels } from "../models/FoundModels";

vi.mock("../../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/api")>();
  return {
    ...actual,
    getInstallStatus: vi.fn(actual.getInstallStatus),
    installBasalt: vi.fn(actual.installBasalt),
    getRole: vi.fn(actual.getRole),
    scanExisting: vi.fn(actual.scanExisting),
    adoptBasalt: vi.fn(actual.adoptBasalt),
    repairAdoptedBasalt: vi.fn(actual.repairAdoptedBasalt),
    adoptModels: vi.fn(actual.adoptModels),
  };
});

const notInstalled = { installed: false, version: null, path: null, doctorOk: false };
const candidate = { dir: "C:\\Users\\Shy\\basalt", exe: "C:\\Users\\Shy\\basalt\\bin\\basalt.exe", via: "home" as const };

beforeEach(() => {
  vi.mocked(api.getRole).mockResolvedValue("host");
  vi.mocked(api.getInstallStatus).mockResolvedValue(notInstalled);
  vi.mocked(api.installBasalt).mockReset().mockReturnValue(new Promise(() => {}) as never);
  vi.mocked(api.adoptBasalt).mockReset();
  vi.mocked(api.repairAdoptedBasalt).mockReset();
});

describe("P29: a Basalt that is already on this PC", () => {
  it("is offered first, and nothing is installed or run until the person clicks", async () => {
    vi.mocked(api.scanExisting).mockResolvedValue({ basalt: [candidate], modelFolders: [], incomplete: false });
    renderWithProviders(<EngineBanner />);
    expect(await screen.findByText(/Found Basalt in/)).toBeTruthy();
    await new Promise((r) => setTimeout(r, 50));
    expect(api.installBasalt).not.toHaveBeenCalled();
    expect(api.adoptBasalt).not.toHaveBeenCalled();
  });

  it("'Use it' adopts that folder", async () => {
    vi.mocked(api.scanExisting).mockResolvedValue({ basalt: [candidate], modelFolders: [], incomplete: false });
    vi.mocked(api.adoptBasalt).mockResolvedValue({ kind: "adopted", version: "0.8.0", path: candidate.dir });
    renderWithProviders(<EngineBanner />);
    await userEvent.click(await screen.findByRole("button", { name: "Use it" }));
    expect(api.adoptBasalt).toHaveBeenCalledWith(candidate.dir);
    expect(await screen.findByText(/Using your Basalt 0.8.0/)).toBeTruthy();
    expect(api.installBasalt).not.toHaveBeenCalled();
  });

  it("'Install a fresh copy' starts the normal install", async () => {
    vi.mocked(api.scanExisting).mockResolvedValue({ basalt: [candidate], modelFolders: [], incomplete: false });
    renderWithProviders(<EngineBanner />);
    await userEvent.click(await screen.findByRole("button", { name: "Install a fresh copy" }));
    await waitFor(() => expect(api.installBasalt).toHaveBeenCalledTimes(1));
  });

  it("installs by itself when nothing was found", async () => {
    vi.mocked(api.scanExisting).mockResolvedValue({ basalt: [], modelFolders: [], incomplete: false });
    renderWithProviders(<EngineBanner />);
    await waitFor(() => expect(api.installBasalt).toHaveBeenCalledTimes(1));
  });

  it("asks before adding missing parts, and only then writes", async () => {
    vi.mocked(api.scanExisting).mockResolvedValue({ basalt: [candidate], modelFolders: [], incomplete: false });
    vi.mocked(api.adoptBasalt).mockResolvedValue({ kind: "needs-parts", version: "0.8.0", missing: ["python"], path: candidate.dir });
    vi.mocked(api.repairAdoptedBasalt).mockResolvedValue({ kind: "adopted", version: "0.8.0", path: candidate.dir });
    renderWithProviders(<EngineBanner />);
    await userEvent.click(await screen.findByRole("button", { name: "Use it" }));
    expect(await screen.findByText(/missing a few parts/)).toBeTruthy();
    expect(api.repairAdoptedBasalt).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Add them" }));
    expect(api.repairAdoptedBasalt).toHaveBeenCalledWith(candidate.dir, true);
  });

  it("an older Basalt offers to install a supported one beside it", async () => {
    vi.mocked(api.scanExisting).mockResolvedValue({ basalt: [candidate], modelFolders: [], incomplete: false });
    vi.mocked(api.adoptBasalt).mockResolvedValue({ kind: "out-of-range", version: "0.6.2", older: true });
    renderWithProviders(<EngineBanner />);
    await userEvent.click(await screen.findByRole("button", { name: "Use it" }));
    expect(await screen.findByText(/Basalt 0.6.2 is older than Onyx Studio has been tested with/)).toBeTruthy();
  });
});

describe("P29: models that are already on this PC", () => {
  it("lists them and adds them only on 'Add them'", async () => {
    vi.mocked(api.scanExisting).mockResolvedValue({
      basalt: [],
      incomplete: false,
      modelFolders: [{ folder: "E:\\Onyx Models", models: [{ id: "E:\\Onyx Models\\a.basalt", name: "Qwen4", files: [], size: 1000, catalogId: "Qwen4" }, { id: "E:\\Onyx Models\\b.basalt", name: "Mine", files: [], size: 10, catalogId: null }] }],
    });
    vi.mocked(api.adoptModels).mockResolvedValue([]);
    renderWithProviders(<FoundModels />);
    expect(await screen.findByText(/Found 2 models in/)).toBeTruthy();
    expect(api.adoptModels).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Add them" }));
    expect(api.adoptModels).toHaveBeenCalledWith("E:\\Onyx Models", ["E:\\Onyx Models\\a.basalt", "E:\\Onyx Models\\b.basalt"]);
    await waitFor(() => expect(screen.queryByText(/Found 2 models/)).toBeNull());
  });
});
