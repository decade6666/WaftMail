# Frontend Development Guidelines

> Best practices for frontend development in this project.

---

## Overview

These guidelines document how the WaftMail frontend (`src/`, React 19 + TypeScript strict + Vite + Tailwind v4 + zustand + Tauri 2) is actually written today. They are derived from the codebase and `CLAUDE.md`; sub-agents read them before writing frontend code.

---

## Guidelines Index

| Guide | Description | Status |
|-------|-------------|--------|
| [Directory Structure](./directory-structure.md) | Module organization and file layout | Filled |
| [Component Guidelines](./component-guidelines.md) | Component patterns, props, styling, a11y, i18n | Filled |
| [Hook Guidelines](./hook-guidelines.md) | Custom hooks, data fetching patterns | Filled |
| [State Management](./state-management.md) | zustand store, selectors, server state | Filled |
| [Quality Guidelines](./quality-guidelines.md) | Code standards, forbidden patterns, checks | Filled |
| [Type Safety](./type-safety.md) | Type organization, validation, forbidden casts | Filled |

---

## Key Facts

- Stack: React 19, TypeScript 5.8 (`strict`), Vite 6, Tailwind CSS v4, zustand 5, motion (`motion/react`), Radix UI, HeroUI (recipient field only), lucide-react, sonner, Tiptap, cmdk, DOMPurify.
- One main store: `src/store/useWaftmailStore.ts`; Tauri calls only through `api` in `src/lib/tauri.ts`.
- All UI text goes through `uiText(...)` from `@/i18n` with Simplified Chinese source strings as keys; catalogs in `src/i18n/messages/`.
- Design tokens are CSS variables (`--waftmail-*`) in `src/styles/index.css`, used via Tailwind arbitrary values.
- Checks: `pnpm typecheck`, `pnpm build`, `pnpm test:i18n`, `pnpm test:unit`, `pnpm test:browser`; Rust: `cargo test --locked --manifest-path src-tauri/Cargo.toml`. No ESLint/Prettier config exists.

---

**Language**: All documentation is written in **English**.
