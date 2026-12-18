import { ChevronDown } from "lucide-react";
import type { Instruction } from "../../lib/api";
import { Menu } from "../../components/Menu";

/** "Instructions: Coding helper ▾" in the chat header. Choosing one applies to the next messages in this chat. */
export function InstructionPicker({ instructions, value, onChange, onManage, disabled }: { instructions: Instruction[]; value: string | null; onChange: (id: string | null) => void; onManage: () => void; disabled?: boolean }) {
  const current = instructions.find((i) => i.id === value) ?? null;
  return (
    <Menu
      align="right"
      disabled={disabled}
      ariaLabel={`Instructions: ${current?.name ?? "None"}`}
      label={
        <>
          <span className="max-w-40 truncate">Instructions: {current?.name ?? "None"}</span>
          <ChevronDown size={14} aria-hidden="true" />
        </>
      }
      items={[
        { id: "none", label: "None", checked: current === null, onSelect: () => onChange(null) },
        ...instructions.map((i) => ({ id: i.id, label: i.name, checked: i.id === current?.id, onSelect: () => onChange(i.id) })),
        { id: "manage", label: "Manage instructions…", onSelect: onManage },
      ]}
    />
  );
}
