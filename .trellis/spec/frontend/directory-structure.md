# Directory Structure

> How frontend code is organized in this project.

---

## Overview

WaftMail's UI is a Tauri 2 desktop app: React 19 + TypeScript (strict) + Vite 6 + Tailwind CSS v4. The frontend lives entirely under `src/` and talks to Rust only through `src/lib/tauri.ts`. There is no router and no per-feature folder: screens are top-level components, and feature logic is split between `src/store/`, `src/hooks/` and `src/lib/`.

Path alias: `@/*` → `src/*` (see `tsconfig.json`). Always import through `@/...`, never long relative chains.

---

## Directory Layout

```
src/
├── main.tsx              Entry: error boundary, StartupGate, compose-window split, lazy App
├── App.tsx               Main window shell: layout, lazy modals, hotkeys, update check
├── components/           UI components (flat, one PascalCase file per component)
│   └── motion/           Small shared animation wrappers (FadeSlide, PressButton, ...)
├── hooks/                App-level React hooks (useHotkeys, useDesktopUpdater, ...)
├── store/
│   └── useWaftmailStore.ts   Single zustand store for the whole window
├── lib/                  Pure TypeScript helpers and domain logic, one concern per file
│   ├── tauri.ts          Typed wrapper over Tauri `invoke` / events (`api.*`)
│   ├── firstRun.ts       Small zustand store (first-run tour state)
│   ├── mailConfirmation.ts   Small zustand store (confirmation dialog state)
│   └── ...               Reply, triage, sanitizer, motion tokens, formatters, ...
├── types/
│   └── mail.ts           All shared domain types (Account, ThreadSummary, ...)
├── i18n/
│   ├── index.ts          uiText / uiDiagnostic / useUiLanguage
│   ├── catalog.ts        Translation lookup and placeholder substitution
│   ├── languages.ts      Supported languages, detection, normalization
│   └── messages/         en.json, zh-Hant.json, ja.json, fr.json, es.json
├── styles/
│   └── index.css         Tailwind import + all --waftmail-* design tokens (light/dark)
└── assets/providers/     Provider icons
```

Tests live outside `src/`:

```
tests/
├── ui-localization.test.mjs   i18n catalog and language checks
├── unit/                      node:test unit tests of pure src/lib modules
├── browser/                   Real WebKit/Chromium tests of sanitizer, dark mode, time display
├── native/                    Rust-side test fixtures
└── support/                   Shared test helpers
```

---

## Module Organization

- **Pure logic goes in `src/lib/<concern>.ts`** (e.g. `threadSelection.ts`, `triage.ts`, `listTime.ts`). These modules have no React imports and are unit-tested from `tests/unit/*.test.mjs`. This is the preferred place for anything testable without a browser.
- **Window-wide state goes in `src/store/useWaftmailStore.ts`.** Do not create a second big store. Tiny, self-contained state machines (first-run tour, mail confirmation) use their own small `create()` store in `src/lib/`.
- **Tauri calls go through `src/lib/tauri.ts`'s `api` object.** Components and the store never call `invoke` directly, except the updater plugin calls inside `src/hooks/useDesktopUpdater.ts`. Each method wraps one Rust command with typed arguments and return type.
- **Shared domain types live in `src/types/mail.ts`.** Component-local types stay in the component file.
- **New screens/modals are flat files in `src/components/`.** Heavy modals (`SettingsModal`, `CommandPalette`, `MovePicker`, `AddAccountModal`, `MailTodos`, `FirstRunTour`) are `React.lazy`-loaded from `App.tsx`; small always-mounted pieces are imported directly.
- **New components should reuse existing ones** (`ModalDialog`, `KeyCap`, `SettingsRows`, `ProviderIcon`, `cn`) before adding a new primitive.

---

## Naming Conventions

| Kind | Convention | Examples |
| --- | --- | --- |
| Component file | `PascalCase.tsx`, named export `export function PascalCase` | `ModalDialog.tsx`, `TriageChips.tsx` |
| Hook file | `useCamelCase.ts`, exported `useCamelCase` | `useHotkeys.ts`, `useJsonStable.ts` |
| Lib module | `camelCase.ts`, named exports | `replyQuote.ts`, `messageBody.ts` |
| Types | `PascalCase` interfaces/types in `types/mail.ts` | `ThreadSummary`, `ComposeDraft` |
| Constants | `UPPER_SNAKE_CASE` at module top | `NARROW_BREAKPOINT`, `SPRING_GENTLE` |
| Test file | `camelCase.test.mjs` | `threadSelection.test.mjs` |
| Store selectors | `useWaftmailStore((s) => s.x)` or `useWaftmailSelect("a", "b")` | see [state-management.md](./state-management.md) |

Only `src/App.tsx` uses a default export (`export default App`); every other module uses named exports. Lazy imports therefore map the named export: `import("@/components/MailTodos").then((m) => ({ default: m.MailTodos }))`.

---

## Examples

- Pure helper with unit test: `src/lib/threadSelection.ts` + `tests/unit/threadSelection.test.mjs`
- Tauri command wrapper: `src/lib/tauri.ts` (`api.listThreads`, `api.sendMessage`, ...)
- Lazy-loaded modal: `src/components/SettingsModal.tsx` imported in `src/App.tsx`
- Shared animation wrappers: `src/components/motion/`
