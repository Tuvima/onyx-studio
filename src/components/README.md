# Shared components

Reuse these; do not rebuild them in a screen. Import from `src/components` (the `index.ts` re-exports everything). All are dark-theme, ember-accent, keyboard-friendly, and work down to 390 px. Icons come from `lucide-react` (always `aria-hidden` unless they are the only content of a button, which then needs `aria-label`).

| Component | Props (main ones) | Notes |
| --- | --- | --- |
| `Button` | `variant` `primary`/`secondary`/`ghost`/`danger`, `size` `sm`/`md`/`lg`, `iconOnly`, `leading`, any `<button>` prop | One `primary` per screen area. Icon-only needs `aria-label`. Default `type="button"`. |
| `Card` | `title?`, `description?`, `className` | `stone-900` panel, 12 px radius; `title` renders an `<h2>`. |
| `Badge` / `Pill` | `tone` `neutral`/`ember`/`ok`/`warn`/`error`, `icon?` | Never colour alone: add an icon or a word. |
| `Switch` | `checked`, `onChange(checked)`, `label`, `disabled?` | `role="switch"`. |
| `Progress` | `value?` (0–100, omit for working…), `label` | Pair with a Cancel button for anything slow. |
| `Select` | `value`, `onChange(value)`, `options[{value,label}]`, `label`, `hideLabel?` | Native `<select>`, styled. |
| `Menu` | `label`, `ariaLabel?`, `items[{id,label,onSelect,checked?,danger?}]`, `align`, `up` | Button + popup list (Thinking picker, row menus). |
| `Dialog` | `open`, `onClose`, `title`, `description?`, `footer?`, children | Esc / backdrop close, focus trapped and restored. Put the primary action last in `footer`. |
| `EmptyState` | `icon?`, `title`, `description?`, `action?` | For every list with nothing in it. |
| `ErrorState` | `message`, `fixLabel?`, `onFix?`, `details?` | What happened + **one** fix button; `details` sits behind "Show details". Use `toShownError(e)` to turn a caught API error into `{message, fix, details}`. |
| `Sidebar` | none (reads projects, chats and server status itself) | Logo, nav (`navItems`), Projects with nested chats, Other chats, running-model card. Top bar below 768 px. |
| `ModelPicker` | `value: ModelRef \| null`, `onChange(ref)`, `variant` `header`/`field`, `placeholder?`, `align` | Tabs On this PC / Get models (search, paste a Hugging Face link, fit tags, download) / Cloud. `onChange` only reports the choice; the screen decides what to do (the chat starts the model if needed). |

Helpers: `cx(...)` joins class names; `formatBytes`, `formatWhen`; `useModelDirectory()` returns `describe(ref) -> { name, where, cloud }` so any screen can show "Qwen4 35B · On this PC" or "Claude Sonnet · Anthropic"; `providerName(id)`.

## App wiring
- `main.tsx` calls `initTransport()` once, then renders `QueryClientProvider` > `HashRouter` > `App`.
- Read with TanStack Query. Shared query keys (invalidate them after a change): `["projects"]`, `["chats"]`, `["chat", id]`, `["server-status"]`, `["local-models"]`, `["catalog"]`, `["providers"]`, `["cloud-models", providerId]`, `["downloads"]`, `["settings"]`.
- Tests render with `renderWithProviders(<Screen />, "/route")` from `src/test-utils.tsx`. Outside Tauri the API returns in-memory preview data, so screens can be tested without mocks.
- New screens add a `<Route>` in `src/App.tsx`. The Cloud tab's "Add a key" links to `/settings?tab=cloud`.
