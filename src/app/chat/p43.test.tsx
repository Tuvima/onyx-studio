import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "../../App";
import * as api from "../../lib/api";
import type { ImageModel, Message } from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { Composer } from "./Composer";
import { usePrefs } from "./prefs";
import { speakable } from "../../lib/voice/readAloud";
import { samplesToBase64, toSpeechSamples } from "../../lib/voice/pcm";
import { MessageList } from "./MessageList";
import { startRecording } from "../../lib/voice/recorder";

vi.mock("../../lib/voice/recorder", () => ({
  startRecording: vi.fn(async () => ({ stop: async () => "UENN", cancel: () => {} })),
  micErrorMessage: (e: unknown) => String(e),
}));

const ready = { available: true, modelReady: true, modelBytes: 147_951_465 };
const baseProps = { attachments: [], onAttach: () => {}, onRemoveAttachment: () => {}, thinking: "quick" as const, onThinking: () => {}, generating: false, onStop: () => {} };

afterEach(() => vi.restoreAllMocks());

describe("P43: speaking instead of typing", () => {
  it("puts what you said in the box to review and never sends it", async () => {
    vi.spyOn(api, "getSpeechStatus").mockResolvedValue(ready);
    const transcribe = vi.spyOn(api, "transcribeAudio").mockResolvedValue("remind me to buy milk");
    const onSend = vi.fn();
    renderWithProviders(<Composer {...baseProps} onSend={onSend} />);
    const mic = await screen.findByRole("button", { name: "Speak instead of typing" });
    await userEvent.click(mic); // tap to start
    expect(await screen.findByText(/Listening/)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: /Stop and turn what you said into text/ }));
    await waitFor(() => expect((screen.getByLabelText("Message") as HTMLTextAreaElement).value).toBe("remind me to buy milk"));
    expect(transcribe).toHaveBeenCalledWith("UENN");
    expect(onSend).not.toHaveBeenCalled();
    // A second recording adds to what is there.
    transcribe.mockResolvedValue("and eggs");
    await userEvent.click(screen.getByRole("button", { name: "Speak instead of typing" }));
    await userEvent.click(await screen.findByRole("button", { name: /Stop and turn/ }));
    await waitFor(() => expect((screen.getByLabelText("Message") as HTMLTextAreaElement).value).toBe("remind me to buy milk and eggs"));
    expect(onSend).not.toHaveBeenCalled();
  });

  it("a hold let go while the microphone is still starting stops it as soon as it starts", async () => {
    vi.spyOn(api, "getSpeechStatus").mockResolvedValue(ready);
    const transcribe = vi.spyOn(api, "transcribeAudio").mockResolvedValue("hello");
    let started!: (r: { stop: () => Promise<string>; cancel: () => void }) => void;
    const stop = vi.fn(async () => "UENN");
    vi.mocked(startRecording).mockImplementationOnce(() => new Promise((res) => (started = res)));
    const now = vi.spyOn(Date, "now").mockReturnValue(1_000);
    renderWithProviders(<Composer {...baseProps} onSend={() => {}} />);
    const mic = await screen.findByRole("button", { name: "Speak instead of typing" });
    await userEvent.pointer({ keys: "[MouseLeft>]", target: mic });
    now.mockReturnValue(2_000); // held for a second, let go before the system said yes
    fireEvent.pointerUp(mic);
    started({ stop, cancel: () => {} });
    await waitFor(() => expect(stop).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(transcribe).toHaveBeenCalledWith("UENN"));
  });

  it("offers the one-time model download first and says nothing leaves the computer", async () => {
    vi.spyOn(api, "getSpeechStatus").mockResolvedValue({ ...ready, modelReady: false });
    const download = vi.spyOn(api, "downloadSpeechModel").mockResolvedValue(ready);
    renderWithProviders(<Composer {...baseProps} onSend={() => {}} />);
    await userEvent.click(await screen.findByRole("button", { name: "Speak instead of typing" }));
    expect(screen.getByText(/about 148 MB from Hugging Face/)).toBeTruthy();
    expect(screen.getByText(/Onyx Studio uses the microphone only while you hold the button\. Speech is turned into text on this device\./)).toBeTruthy();
    expect(download).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: /Download \(148 MB\)/ }));
    await waitFor(() => expect(download).toHaveBeenCalledTimes(1));
  });

  it("has no microphone button where speech can't run (phones)", async () => {
    const status = vi.spyOn(api, "getSpeechStatus").mockResolvedValue({ available: false, modelReady: false, modelBytes: 0 });
    renderWithProviders(<Composer {...baseProps} onSend={() => {}} />);
    await waitFor(() => expect(status).toHaveBeenCalled());
    expect(screen.queryByRole("button", { name: "Speak instead of typing" })).toBeNull();
  });

  it("recordings become 16 kHz 16-bit samples", () => {
    const s = toSpeechSamples([new Float32Array(48_000).fill(0.5)], 48_000);
    expect(s.length).toBe(16_000);
    expect(s[0]).toBeCloseTo(0.5);
    expect(atob(samplesToBase64(new Float32Array([0, 1, -1]))).length).toBe(6);
  });
});

describe("P43: read aloud", () => {
  const synth = { speak: vi.fn(), cancel: vi.fn() };
  beforeEach(() => {
    synth.speak.mockClear();
    synth.cancel.mockClear();
    vi.stubGlobal("speechSynthesis", synth);
    vi.stubGlobal("SpeechSynthesisUtterance", class { text: string; constructor(t: string) { this.text = t; } });
    usePrefs.setState({ readAloud: false });
  });
  afterEach(() => vi.unstubAllGlobals());

  it("speaks formatting-free text and stops when a new message starts", async () => {
    vi.spyOn(api, "getSpeechStatus").mockResolvedValue({ available: false, modelReady: false, modelBytes: 0 });
    renderWithProviders(<App />, "/chat");
    await userEvent.type(await screen.findByLabelText("Message"), "Hello there");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    const speaker = await screen.findByRole("button", { name: "Read this reply aloud" }, { timeout: 4000 });
    await userEvent.click(speaker);
    expect(synth.speak).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "Stop reading aloud" })).toBeTruthy();
    const cancelsBefore = synth.cancel.mock.calls.length;
    await userEvent.type(screen.getByLabelText("Message"), "And another");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(synth.cancel.mock.calls.length).toBeGreaterThan(cancelsBefore);
    await waitFor(() => expect(screen.queryByRole("button", { name: "Stop reading aloud" })).toBeNull());
  });

  it("reads each new reply by itself only when the Advanced option is on", async () => {
    usePrefs.setState({ readAloud: true });
    vi.spyOn(api, "getSpeechStatus").mockResolvedValue({ available: false, modelReady: false, modelBytes: 0 });
    renderWithProviders(<App />, "/chat");
    await userEvent.type(await screen.findByLabelText("Message"), "Hi");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(synth.speak).toHaveBeenCalledTimes(1), { timeout: 4000 });
  });

  it("drops marks the voice would say out loud", () => {
    expect(speakable("## Title\n**bold** and `code` [a link](https://x.y)\n- item")).toBe("Title bold and code a link item");
  });
});

const picture: ImageModel = { provider: "openai", providerLabel: "OpenAI", model: "gpt-image-1", name: "GPT Image 1", cost: "about $0.04", paid: true };

describe("P44: pictures from cloud models", () => {
  it("hides the action when no connected provider makes pictures", async () => {
    const list = vi.spyOn(api, "listImageModels").mockResolvedValue([]);
    renderWithProviders(<Composer {...baseProps} onSend={() => {}} onMakePicture={async () => {}} />);
    await waitFor(() => expect(list).toHaveBeenCalled());
    expect(screen.queryByRole("button", { name: /Make a picture/ })).toBeNull();
  });

  it("shows the cost and that it is paid and cloud before anything is made", async () => {
    vi.spyOn(api, "listImageModels").mockResolvedValue([picture]);
    vi.spyOn(api, "estimateImageCost").mockResolvedValue("about $0.04");
    const onMake = vi.fn(async () => {});
    renderWithProviders(<Composer {...baseProps} onSend={() => {}} onMakePicture={onMake} />);
    await userEvent.type(screen.getByLabelText("Message"), "a red fox in the snow");
    await userEvent.click(await screen.findByRole("button", { name: /Make a picture/ }));
    expect(await screen.findByText("Cost: about $0.04 for one picture")).toBeTruthy();
    expect(screen.getByText(/Paid · leaves this PC/)).toBeTruthy();
    expect(screen.getByText(/your description is sent to OpenAI/)).toBeTruthy();
    expect(onMake).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: /Make the picture \(about \$0\.04\)/ }));
    await waitFor(() => expect(onMake).toHaveBeenCalledWith("a red fox in the snow", picture));
    await waitFor(() => expect((screen.getByLabelText("Message") as HTMLTextAreaElement).value).toBe(""));
  });

  it("needs a description before it can make anything", async () => {
    vi.spyOn(api, "listImageModels").mockResolvedValue([picture]);
    renderWithProviders(<Composer {...baseProps} onSend={() => {}} onMakePicture={async () => {}} />);
    await userEvent.click(await screen.findByRole("button", { name: /Make a picture/ }));
    expect(screen.getByText(/Type what the picture should show/)).toBeTruthy();
    expect((screen.getByRole("button", { name: /Make the picture/ }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("shows a picture kept with the chat, with a way to save it", async () => {
    const read = vi.spyOn(api, "readAttachment").mockResolvedValue({ name: "picture.png", mime: "image/png", data: "iVBORw0KGgo=" });
    const m: Message = { id: "a", role: "assistant", parts: [{ kind: "image", file: "attachments/c1/x-picture.png", mime: "image/png" }], model: { provider: "openai", model: "gpt-image-1" }, stats: null, reasoning: null, createdAt: "", note: "Made by a paid cloud model." };
    renderWithProviders(<MessageList chatId="c1" messages={[m]} model={null} />);
    expect(await screen.findByRole("img", { name: /picture made by a cloud model/ })).toBeTruthy();
    expect(read).toHaveBeenCalledWith("c1", "attachments/c1/x-picture.png");
    expect(screen.getByRole("button", { name: "Save this picture" })).toBeTruthy();
    expect(screen.getByText("Made by a paid cloud model.")).toBeTruthy();
  });
});
