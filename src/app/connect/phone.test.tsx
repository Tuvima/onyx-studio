import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";

const scannerMock = {
  checkPermissions: vi.fn(),
  requestPermissions: vi.fn(),
  scan: vi.fn(),
  cancel: vi.fn(),
  Format: { QRCode: "QR_CODE" },
};
vi.mock("@tauri-apps/plugin-barcode-scanner", () => scannerMock);

import { forgetHost, getHardwareReport, getPairedHost, isMobile, looksLikePairingCode, pairWithQr, scanPairingCode, setMobilePlatformForTests } from "../../lib/api";
import { ConnectRoute } from "./index";

const PAIRING = "onyx://pair?host=192.168.1.20&port=47600&fp=" + "ab".repeat(32) + "&code=482913";

describe("phone pairing: scanning a QR code", () => {
  beforeEach(() => {
    setMobilePlatformForTests("android");
    scannerMock.checkPermissions.mockReset().mockResolvedValue("granted");
    scannerMock.requestPermissions.mockReset().mockResolvedValue("granted");
    scannerMock.scan.mockReset();
    scannerMock.cancel.mockReset().mockResolvedValue(undefined);
  });
  afterEach(async () => {
    setMobilePlatformForTests(undefined);
    await forgetHost();
  });

  it("knows it is on a phone, and a phone has nothing to check", async () => {
    expect(isMobile()).toBe(true);
    const report = await getHardwareReport();
    expect(report.role).toBe("client");
    expect(report.gpus).toHaveLength(0);
    setMobilePlatformForTests(null);
    expect(isMobile()).toBe(false);
  });

  it("only accepts text that is a pairing link", async () => {
    expect(looksLikePairingCode(PAIRING)).toBe(true);
    expect(looksLikePairingCode("https://example.com")).toBe(false);
    await expect(pairWithQr("https://example.com", "Phone")).rejects.toMatchObject({ code: "invalid" });
    expect((await pairWithQr(PAIRING, "Phone")).hostName).toBe("Desktop PC");
  });

  it("asks for the camera, and says what to do when it is refused", async () => {
    scannerMock.checkPermissions.mockResolvedValue("denied");
    scannerMock.requestPermissions.mockResolvedValue("denied");
    await expect(scanPairingCode()).rejects.toMatchObject({ code: "camera-denied" });
    expect(scannerMock.scan).not.toHaveBeenCalled();
  });

  it("scans, pairs and shows the connected PC", async () => {
    scannerMock.scan.mockResolvedValue({ content: PAIRING, format: "QR_CODE" });
    renderWithProviders(<ConnectRoute />, "/connect");
    await userEvent.click(await screen.findByRole("button", { name: "Scan the code" }));
    expect(scannerMock.scan).toHaveBeenCalledWith({ windowed: true, formats: ["QR_CODE"] });
    expect(await screen.findByText("Connected")).toBeTruthy();
    expect((await getPairedHost())?.hostName).toBe("Desktop PC");
    expect(screen.getByRole("button", { name: "Start chatting" })).toBeTruthy();
  });

  it("refuses a QR code that is not an Onyx pairing code", async () => {
    scannerMock.scan.mockResolvedValue({ content: "https://example.com", format: "QR_CODE" });
    renderWithProviders(<ConnectRoute />, "/connect");
    await userEvent.click(await screen.findByRole("button", { name: "Scan the code" }));
    expect(await screen.findByText(/isn't an Onyx Studio pairing code/)).toBeTruthy();
    expect(await getPairedHost()).toBeNull();
  });

  it("goes back quietly when the person cancels the camera", async () => {
    // The scan ends only when cancel is called, so the overlay cannot close before the click lands.
    let rejectScan: (e: Error) => void = () => {};
    scannerMock.scan.mockImplementation(() => new Promise((_resolve, reject) => { rejectScan = reject; }));
    scannerMock.cancel.mockImplementation(async () => { rejectScan(new Error("cancelled")); });
    renderWithProviders(<ConnectRoute />, "/connect");
    await userEvent.click(await screen.findByRole("button", { name: "Scan the code" }));
    expect(await screen.findByTestId("scan-overlay")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(scannerMock.cancel).toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByTestId("scan-overlay")).toBeNull());
    expect(screen.queryByText(/cancelled/)).toBeNull();
  });

  it("still lets the person type the code, and says what to do away from home", async () => {
    renderWithProviders(<ConnectRoute />, "/connect");
    expect(await screen.findByRole("heading", { name: "Or type the code" })).toBeTruthy();
    // The browser preview finds one PC; the typed path stays available.
    expect(await screen.findByRole("button", { name: "Connect" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Use a cloud AI instead" })).toBeTruthy();
  });
});
