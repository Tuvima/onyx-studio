import type { Instruction } from "../../lib/api";
import { Button } from "../../components/Button";
import { Dialog } from "../../components/Dialog";
import { cx } from "../../components/cx";

/** The one-line explanation shown with "Instructions" in the chat menu. */
export const INSTRUCTIONS_HELP = "Standing directions for this chat, such as \u201Canswer with code first\u201D. Make your own in Settings.";

/** Opens from the chat's ⋯ menu. Choosing one applies to the next messages in this chat. */
export function InstructionPicker({ open, onClose, instructions, value, onChange, onManage }: { open: boolean; onClose: () => void; instructions: Instruction[]; value: string | null; onChange: (id: string | null) => void; onManage: () => void }) {
  const rows: Array<{ id: string | null; name: string }> = [{ id: null, name: "None" }, ...instructions.map((i) => ({ id: i.id, name: i.name }))];
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Instructions"
      description={INSTRUCTIONS_HELP}
      footer={
        <>
          <Button variant="ghost" onClick={onManage}>
            Manage instructions…
          </Button>
          <Button variant="secondary" onClick={onClose}>
            Done
          </Button>
        </>
      }
    >
      <div role="radiogroup" aria-label="Instructions" className="flex flex-col gap-0.5">
        {rows.map((r) => (
          <button
            key={r.id ?? "none"}
            type="button"
            role="radio"
            aria-checked={r.id === value}
            onClick={() => {
              onChange(r.id);
              onClose();
            }}
            className={cx("flex min-h-10 cursor-pointer items-center rounded-lg border-0 px-2.5 text-left text-stone-200 hover:bg-stone-850", r.id === value ? "bg-stone-850 font-semibold text-stone-50" : "bg-transparent")}
          >
            {r.name}
          </button>
        ))}
      </div>
    </Dialog>
  );
}
