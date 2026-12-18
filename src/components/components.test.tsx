import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Badge, Button, Dialog, EmptyState, ErrorState, Progress, Select, Switch } from ".";

describe("shared components", () => {
  it("Switch toggles and exposes its state", async () => {
    const onChange = vi.fn();
    render(<Switch checked={false} onChange={onChange} label="Start with Windows" />);
    const sw = screen.getByRole("switch", { name: "Start with Windows" });
    expect(sw.getAttribute("aria-checked")).toBe("false");
    await userEvent.click(sw);
    expect(onChange).toHaveBeenCalledWith(true);
  });

  it("Progress reports its value", () => {
    render(<Progress value={43} label="Downloading Gemma" />);
    expect(screen.getByRole("progressbar", { name: "Downloading Gemma" }).getAttribute("aria-valuenow")).toBe("43");
  });

  it("ErrorState has one fix button and hides details until asked", async () => {
    const fix = vi.fn();
    render(<ErrorState message="Your AI isn't running." fixLabel="Start your AI" onFix={fix} details="exit code 1" />);
    expect(screen.queryByText("exit code 1")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Start your AI" }));
    expect(fix).toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Show details" }));
    expect(screen.getByText("exit code 1")).toBeTruthy();
  });

  it("Dialog closes with Escape and names itself", async () => {
    const onClose = vi.fn();
    render(
      <Dialog open onClose={onClose} title="New project">
        <input aria-label="Name" />
      </Dialog>,
    );
    expect(screen.getByRole("dialog", { name: "New project" })).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    expect(onClose).toHaveBeenCalled();
  });

  it("Select, Badge, EmptyState and Button render", async () => {
    const onChange = vi.fn();
    render(
      <>
        <Select label="Order" value="a" onChange={onChange} options={[{ value: "a", label: "A" }, { value: "b", label: "B" }]} />
        <Badge tone="ok">Fits on GPU</Badge>
        <EmptyState title="Nothing here" description="Add something." action={<Button variant="primary">Add</Button>} />
      </>,
    );
    await userEvent.selectOptions(screen.getByLabelText("Order"), "b");
    expect(onChange).toHaveBeenCalledWith("b");
    expect(screen.getByText("Fits on GPU")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Add" })).toBeTruthy();
  });
});
