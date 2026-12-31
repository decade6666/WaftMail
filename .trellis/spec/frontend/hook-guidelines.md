# Hook Guidelines

> How hooks are used in this project.

---

## Overview

There are only four app-level hooks in `src/hooks/`: `useHotkeys`, `useDesktopUpdater`, `useJsonStable`, `useDecisionPhishingHints`. Everything else is either a zustand store (`src/store/useWaftmailStore.ts`, `src/lib/firstRun.ts`, `src/lib/mailConfirmation.ts`), a pure helper in `src/lib/`, or a plain `useEffect` inside a component.

---

## Custom Hook Patterns

- Hooks live in `src/hooks/useXxx.ts` with a named export `export function useXxx(...)`.
- Hooks wrap effects or external integrations (keyboard listener, Tauri updater, memoized JSON identity, derived phishing hints). They do not hold domain state that belongs in the store.
- Clean up listeners and subscriptions in the effect return:

```ts
useEffect(() => {
  window.addEventListener("keydown", onKeyDown);
  return () => window.removeEventListener("keydown", onKeyDown);
}, [...]);
```

- Async state that resolves after unmount uses an `active`/`cancelled` flag before calling `setState` (see `useDesktopUpdater`).
- Hook inputs are passed as plain arguments (e.g. `useHotkeys(paused: boolean)`, `useDesktopUpdater(saveOpenDraft)`); hooks return an object of state and callbacks (`UpdateNotice`, `checkForUpdate`, ...) rather than a long tuple.
- Returned callbacks are wrapped in `useCallback` with complete dependency arrays; mutable handles are `useRef`.

---

## Data Fetching

- There is no React Query/SWR. All Rust calls go through `api` in `src/lib/tauri.ts`, which wraps Tauri `invoke` with typed args/returns.
- Fetches triggered by the app lifecycle live in the store's async actions (`useWaftmailStore.ts`: `bootstrap`, `loadMoreThreads`, `refresh`, ...) or in the owning hook (`useDesktopUpdater`). Components call those actions; they do not call `api` for list state directly.
- Components may call `api` directly only for one-off user actions (e.g. `api.extractMailTodos(...)` in `App.tsx`) and must handle errors with `toast.error(uiDiagnostic(reason))`.
- Tauri events are subscribed with `listen(...)` from `@tauri-apps/api/event` in the hook/store that owns them and unsubscribed on cleanup.

---

## Naming Conventions

- Hooks are named `useXxx` and exported as named exports.
- Zustand stores are also named `useXxxStore` / `useXxx` and created with `create<T>()`; components subscribe with a selector.
- Helper hooks that compute a derived value are `useXxx` (e.g. `useJsonStable`, `useDecisionPhishingHints`).
- `src/lib/` files that are not hooks must not start with `use` unless they export a hook/store.

---

## Common Mistakes

- Creating a new global store in `src/hooks/` — put tiny stores in `src/lib/` (like `firstRun.ts`) or extend `useWaftmailStore`.
- Calling `api.*` inside a render or effect without a cancellation flag.
- Registering global keyboard listeners without respecting `data-ignore-keyboard` / editable targets (see `isEditableElement` in `useHotkeys.ts`) and without cleanup.
- Adding a hook for logic that is pure — pure functions belong in `src/lib/` and can be unit-tested with `tests/unit/`.
