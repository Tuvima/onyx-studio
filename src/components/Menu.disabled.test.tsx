import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { Menu } from "./Menu";

describe("Menu disabled", () => {
  it("cannot be opened while disabled (used for the chat pickers while an answer is written)", async () => {
    render(<Menu label="Pick" disabled items={[{ id: "a", label: "A", onSelect: () => undefined }]} />);
    const button = screen.getByRole("button", { name: "Pick" });
    expect((button as HTMLButtonElement).disabled).toBe(true);
    await userEvent.click(button);
    expect(screen.queryByRole("menu")).toBeNull();
  });
});
