# Quality Guidelines

> Code quality standards for frontend development.

---

## Overview

There is no ESLint/Prettier config in the repo; quality is enforced by TypeScript strict mode, the build, the i18n catalog test, unit tests, and the browser tests. Follow the project's CLAUDE.md and `docs/testing.md` for the required checks per change area. Keep files focused; split only along real responsibility boundaries.

---

## Forbidden Patterns

- `any`, `@ts-ignore`, `@ts-expect-error`, `as unknown as` (none exist in `src/`).
- `console.log` / debug logging in production code — the only `console.*` in `src/` is the error-boundary `console.error` in `src/main.tsx`. User-facing feedback uses `toast` from `sonner`; errors shown to users use `toast.error(uiDiagnostic(reason))`.
- Hardcoded user-visible strings — every string goes through `uiText(...)` (and `uiDiagnostic(...)` for error text).
- Hardcoded hex colors for UI chrome — use the `--waftmail-*` variables in `src/styles/index.css` (hex values are only data, e.g. account color choices).
- Calling Tauri `invoke` outside `src/lib/tauri.ts` (except updater plugin calls in `useDesktopUpdater.ts`).
- `dangerouslySetInnerHTML` with unsanitized HTML — sanitize through `src/lib/emailSanitizer.ts` first (see `ComposeWindow.tsx` quote/preview usage).
- Default exports outside `src/App.tsx`.
- Weakening or deleting tests/assertions to make a failing check pass.
- Adding new dependencies or build/lint tooling without confirmation.

---

## Required Patterns

- Named function components; props typed inline; shared types from `@/types/mail`.
- `cn()` for conditional classes; CSS variables via `bg-[var(--waftmail-...)]`.
- Store slices via `useWaftmailStore((s) => s.x)` or `useWaftmailSelect(...)`.
- Motion tokens from `@/lib/motion`; icons from `lucide-react`.
- Pure, testable logic in `src/lib/` with unit tests in `tests/unit/`.
- i18n keys added to all catalogs in `src/i18n/messages/*.json` when adding UI text.

---

## Testing Requirements

Run from the repo root (see `docs/testing.md`):

| Command | What it checks |
| --- | --- |
| `pnpm typecheck` | `tsc --noEmit` |
| `pnpm build` | `tsc && vite build` (required before completion) |
| `pnpm test:i18n` | `tests/ui-localization.test.mjs`: language list, detection, catalog keys/placeholders |
| `pnpm test:unit` | `tests/unit/*.test.mjs` using `node --test` |
| `pnpm test:browser` | Real WebKit/Chromium checks (sanitizer, dark mode, time display); skipped if Playwright browsers are missing |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml` | Rust side |

- Tests are plain `node:test` files in `.mjs`; they import TypeScript sources directly (e.g. `import ... from "../../src/lib/firstRun.ts"`).
- Test names describe behavior; one behavior per test; tests create their own storage/fixtures (see `tests/unit/firstRun.test.mjs` which loads a fresh module copy per storage).
- For UI changes, also verify the actual app flow per the "按改动范围验收" table in `docs/testing.md` (keyboard, narrow window, themes, languages).
- Record the commands run, platform and results in the delivery notes; mark what was not run.

---

## Code Review Checklist

- [ ] Types are strict and shared types come from `src/types/mail.ts`; no `any`/casts.
- [ ] All UI text uses `uiText`/`uiDiagnostic`; new keys added to every catalog.
- [ ] Store subscriptions are narrow (selector or `useWaftmailSelect`); no new global store.
- [ ] Styling uses `--waftmail-*` tokens and `cn()`; motion uses `@/lib/motion` tokens.
- [ ] Overlays use Radix primitives / `ModalDialog`; keyboard and focus handling preserved (`data-ignore-keyboard`).
- [ ] Tauri calls go through `api` in `src/lib/tauri.ts` with typed args/returns.
- [ ] New pure logic has unit tests in `tests/unit/`; `pnpm build`, `pnpm test:i18n`, `pnpm test:unit` pass.
- [ ] No leftover debug logs, dead code or temporary files.
