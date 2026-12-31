# Type Safety

> Type safety patterns in this project.

---

## Overview

TypeScript 5.8 with `strict: true`, `noUnusedLocals`, `noUnusedParameters`, `noFallthroughCasesInSwitch` in `tsconfig.json`. There is no runtime validation library (no Zod/Yup): types come from the Rust command signatures mirrored in `src/types/mail.ts`, and runtime data from `localStorage`, URL-like payloads and Tauri events is parsed with explicit guard functions in `src/lib/` (e.g. `parseReleasedView` in `releasedView.ts`, `normalizeUiLanguage` in `src/i18n/languages.ts`).

---

## Type Organization

- All shared domain types live in `src/types/mail.ts` (`Account`, `ThreadSummary`, `ThreadDetail`, `ComposeDraft`, `AppSettings`, `SyncDataChange`, `ProviderPreset`, ...). Both `src/lib/tauri.ts` and the store import from there.
- Union types are used for closed sets of states, not string: `type ViewMode = "inbox" | "flow" | "todos"`, `listStatus: "loading" | "ready" | "error"`, `resolvedTheme: "light" | "dark"`.
- Component-local types (props, local state interfaces) are defined in the component file, inline for small prop objects, `interface` for state shapes.
- Store state shape is one `interface WaftmailState` in `src/store/useWaftmailStore.ts`; exported helper types (`SettingsTab`) live next to it.
- `import type { ... }` is used for type-only imports; `verbatimModuleSyntax` is not set, but the codebase consistently separates `import type`.

---

## Validation

- Validate external/untrusted input at the boundary and fail fast with a clear message: Rust side validates command payloads; frontend guards parse `localStorage` and event payloads.
- Guard functions are small pure functions returning a normalized value or `null`/default, unit-tested from `tests/unit/`:

```ts
export function parseReleasedView(raw: unknown): ReleasedView | null { ... }
```

- `api.*` methods in `src/lib/tauri.ts` declare the Rust command's return type via `invoke<ReturnType>("command", args)`; keep argument objects matching the Rust `#[tauri::command]` parameter names.
- Do not trust JSON from the web (`trackerRules.json`, `windowsPalette.json`, Tauri events) without narrowing it.

---

## Common Patterns

- Narrowing with `typeof x === "string"`, `in`, and discriminated unions on `kind`/`phase` fields (e.g. `UpdateNotice.phase`, `firstRun` `phase`).
- `Record<K, V>` for lookup maps (`Record<string, SyncStatusPayload>`).
- `Pick<WaftmailState, K>` in `useWaftmailSelect` for typed slice selection.
- `as const` for tuple literal constants (e.g. `EASE_APPLE = [0.22, 1, 0.36, 1] as const`).
- Optional chaining and nullish coalescing for nullable backend fields (`string | null`, `T | undefined`).

---

## Forbidden Patterns

- `any` — there are no `: any` or `as any` usages in `src/`; use `unknown` plus narrowing.
- `@ts-ignore` / `@ts-expect-error` / `as unknown as` — none exist in `src/`; fix the type instead.
- Untyped `invoke(...)` calls outside `src/lib/tauri.ts` (and the updater plugin calls in `useDesktopUpdater.ts`).
- Casting API payloads with `as SomeType` without a guard when the data comes from storage or the web.
- Redefining a domain shape locally instead of importing it from `@/types/mail`.
