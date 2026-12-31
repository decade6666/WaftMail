# Component Guidelines

> How components are built in this project.

---

## Overview

Components are function components with named exports. There is no class-component code except the `AppErrorBoundary` in `src/main.tsx` (React requires a class for error boundaries). Props are typed inline at the parameter list; shared domain types come from `@/types/mail`. State comes from the store or local `useState`; UI primitives come from Radix UI, HeroUI (only `RecipientField.tsx`), `motion/react`, and `lucide-react` icons.

---

## Component Structure

- File starts with imports: React → third-party UI libs → `@/i18n` → `@/lib/*` → `@/store/*` → `@/types/mail`.
- Module-level constants for repeated class strings (e.g. `CHIP`, `CHIP_ON`, `CHIP_OFF` in `src/components/TriageChips.tsx`) come after imports, before the component.
- One component per file; small private sub-components stay in the same file as non-exported `function`s.
- Export the component as a named `export function Name(...)` (or `export const Name = memo(function Name(...) {...})` for hot list rows, e.g. `ThreadRow` in `src/components/MessageList.tsx`, `MessageBodyBlock` in `src/components/ThreadReader.tsx`).
- Side effects use `useEffect` with a cancellation flag for async work:

```tsx
useEffect(() => {
  let cancelled = false;
  void api.listFolders(accountId).then((result) => { if (!cancelled) setFolders(result); });
  return () => { cancelled = true; };
}, [accountId]);
```

- No `React.forwardRef` wrappers; refs are plain props when needed. No context providers are created for app state — use the store.

---

## Props Conventions

- Props are destructured in the signature with an inline object type literal:

```tsx
export function KeyCap({ children, onAccent = false }: { children: ReactNode; onAccent?: boolean }) {
```

- Optional props use `?` with defaults in the destructuring. Callback props are named `onSomething` and typed `(value: T) => void` (e.g. `onOpenChange: (open: boolean) => void` in `ModalDialog`).
- Pass shared types from `@/types/mail` rather than redefining shapes.
- Boolean props use positive names (`open`, `onAccent`, `focusPanelOnOpen`), not negations.
- Do not spread unknown `...props` onto DOM elements; list props explicitly.

---

## Styling Patterns

- Tailwind utility classes only; no CSS modules or styled-components.
- Colors, shadows and surfaces come from CSS variables in `src/styles/index.css`, referenced as Tailwind arbitrary values: `bg-[var(--waftmail-paper)]`, `text-[var(--waftmail-ink-2)]`, `border-[var(--waftmail-border)]`, `bg-[var(--waftmail-accent)]`. Light and dark values are defined together (`:root` and `:root.dark`). Never hardcode a hex color for UI chrome.
- Merge conditional classes with `cn()` from `@/lib/cn` (clsx + tailwind-merge):

```tsx
className={cn("rounded-full px-2.5 text-[11px]", active ? CHIP_ON : CHIP_OFF)}
```

- Reusable class strings are module constants in `UPPER_SNAKE_CASE` (see `TriageChips.tsx`). Inline `style={{}}` is reserved for computed geometry (drag widths, measured heights, dynamic colors from account data).
- Animations use `motion/react` with the shared transitions from `@/lib/motion` (`SPRING_SNAPPY`, `SPRING_GENTLE`, `SPRING_TACTILE`, `TRANSITION_FAST`, `TRANSITION_BASE`, `EASE_APPLE`). Do not invent new spring numbers inline.
- Icons come from `lucide-react` (`import { Check, ChevronDown } from "lucide-react"`).

---

## Accessibility

- Use Radix primitives for interactive overlays: `@radix-ui/react-dialog` (wrapped by `ModalDialog`), `@radix-ui/react-popover`, `@radix-ui/react-dropdown-menu`, `@radix-ui/react-context-menu`, `@radix-ui/react-tooltip`, `@radix-ui/react-switch`. Do not hand-roll modals/menus.
- `ModalDialog` (`src/components/ModalDialog.tsx`) sets `aria-modal`, a `Dialog.Title`, restores focus to the opener on close, and supports `focusPanelOnOpen`. Prefer it over raw `Dialog.Root`.
- Icon-only buttons need `aria-label`; decorative keys/icons use `aria-hidden="true"` (see `KeyCap`).
- Anything that should not trigger global hotkeys (dialogs, editors) is marked `data-ignore-keyboard`; `useHotkeys` checks it.
- Keyboard navigation is required for lists, dialogs and menus (see `useHotkeys` and `CommandPalette`). Platform shortcuts are shown via `KeyCap` (`⌘` on macOS, `Ctrl+` elsewhere).

---

## Text and Localization

- Every user-visible string goes through `uiText("中文源文本")` from `@/i18n`; error messages shown to users go through `uiDiagnostic(error)`. The Simplified Chinese string is the translation key; placeholders are `{0}`, `{1}`.
- Components that render translated text call `useUiLanguage()` (in `App.tsx` or `main.tsx`) so they re-render when the language changes; the top-level `App` and `StartupGate` already subscribe.
- Adding a new string requires adding it to `src/i18n/messages/en.json` (and the other language catalogs) — `pnpm test:i18n` checks that all catalogs share the same keys and placeholders. `zh-CN` is the source and has no JSON file.

---

## Common Mistakes

- Hardcoding English/Chinese text instead of `uiText(...)` breaks `pnpm test:i18n` and the six-language UI.
- Putting business logic inside components instead of `src/lib/` makes it untestable from `tests/unit/`.
- Calling `invoke` directly in a component instead of adding a method to `api` in `src/lib/tauri.ts`.
- Subscribing to the whole store (`useWaftmailStore((s) => s)`) or to new objects per render causes re-render storms; select slices instead (see [state-management.md](./state-management.md)).
- Inline spring/transition values instead of the tokens in `@/lib/motion`.
- Leaving `console.log` in components (only the error boundary logs via `console.error`).
