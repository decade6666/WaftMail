# State Management

> How state is managed in this project.

---

## Overview

State management is zustand 5. The main window uses one large store, `src/store/useWaftmailStore.ts` (`WaftmailState`), covering mail data, navigation, layout, modals and settings. Two small stores live in `src/lib/`: `firstRun.ts` (welcome/tour phase) and `mailConfirmation.ts` (confirmation dialog). There is no Context-based app state and no React Query; server state is fetched through `api` (`src/lib/tauri.ts`) and stored in the zustand store.

---

## State Categories

| Kind | Where | Examples |
| --- | --- | --- |
| Window/domain state | `useWaftmailStore` | `threads`, `folders`, `selectedThreadId`, `settings`, `viewMode`, `focusStack` |
| Small self-contained state machines | `src/lib/firstRun.ts`, `src/lib/mailConfirmation.ts` | first-run phase, pending confirmation |
| Ephemeral UI state | component `useState` | open/closed popovers, hover, input drafts, measured sizes |
| Derived/transient helpers | pure functions in `src/lib/` | `effectiveTriageFilter`, `threadsInListOrder` |
| Persisted layout | `localStorage` via store helpers | `listWidth`, `sidebarCollapsed`, cached UI language |

---

## Subscribing From Components

- Subscribe to individual fields with a selector:

```tsx
const settingsOpen = useWaftmailStore((s) => s.settingsOpen);
const isNarrow = useWaftmailStore((s) => s.viewportWidth < NARROW_BREAKPOINT);
```

- When a component needs several fields, use `useWaftmailSelect("decisionConfig", "triageFilter", ...)` which wraps `useShallow`:

```tsx
const { decisionConfig, triageFilter, setTriageFilter } = useWaftmailSelect(
  "decisionConfig", "triageFilter", "setTriageFilter"
);
```

- Read state outside React (event handlers, effects, other stores) with `useWaftmailStore.getState()` and call actions directly (see `useHotkeys.ts`).
- Selectors must return stable values; never return a new array/object literal without `useShallow` or a pure helper.

---

## When to Use Global State

- Put state in `useWaftmailStore` when more than one screen/component needs it, when it comes from the Rust backend, or when it must survive modal open/close and background release/restore.
- Keep it local (`useState`) when only one component tree uses it (dialog form fields, popover open state, hover).
- Do not create a new store for a feature that already belongs to the main window; extend `WaftmailState` with fields and actions.
- Actions are defined inside `create<WaftmailState>((set, get) => ({ ... }))`; async actions read current state via `get()` and update via `set({...})`. Do not mutate state objects in place.

---

## Server State

- `api` in `src/lib/tauri.ts` is the only boundary to Rust. The store holds the latest results (`threads`, `activeDetail`, `accounts`, `folders`, `syncStatus`, ...) and status flags (`listStatus: "loading" | "ready" | "error"`).
- Long-lived caches for message bodies and sanitized HTML are separate modules in `src/lib/` (`bodyCache.ts`, `sanitizeCache.ts`, `darkFormatter.ts`, `lru.ts`) with explicit `trim*`/`clear*` functions called by the store (e.g. `trimInactiveCaches`).
- Sync events from Tauri update the store through `refreshAll(changes)` / `refreshThreads(changes)` (helpers `hasChangedThreads`, `changedThread` decide what changed); list queries carry a version/scope guard so stale async results do not overwrite newer state (see `loadMoreThreads`).

---

## Common Mistakes

- Creating a new object/array inside a selector, causing re-renders on every store write.
- Subscribing to the whole state (`useWaftmailStore((s) => s)`) — only `useWaftmailSelect` with named keys is allowed.
- Storing derived values in state instead of computing them with pure helpers.
- Mutating `get().someArray.push(...)`; always `set` a new value.
- Putting one-off form state into the global store.
- Calling `set` after an awaited `api` call without checking that the list scope/version still matches (stale response overwrite).
