# UI Polish & GSAP Animation Design (R5 refinement)

**Date:** 2026-12-18  
**Scope:** `crates/ifm-ui` only (plus its tests and build script). No engine, CLI, schema, safety, or state-name changes.

## Intent

Make the seven-section Tauri v2 review surface feel calm, minimal, and responsive without loosening any safety guarantee or adding a frontend toolchain. The user asked for a visually better UI with smooth GSAP animations, minimal and user-friendly, using the best integration for the Rust build.

## Goals

- Keep Tauri v2 with plain HTML/CSS/JS and **no Node/frontend build step**.
- Vendor GSAP 3 core locally at `crates/ifm-ui/ui/vendor/gsap.min.js` (loaded via `<script src>`), compatible with `script-src 'self'` and offline use.
- Apply a minimal dark visual system: slate surfaces, single blue accent, Segoe UI, softer borders, generous spacing, clear focus states.
- Add smooth GSAP motion: sliding sidebar active indicator, section fade/slide, stat count-up, table row stagger, toast slide-in, approval dialog scale-in, recovery banner slide-down, graph node fade-in.
- Respect `prefers-reduced-motion: reduce`; animations are skipped, content appears immediately.
- Add friendly empty-state rows for empty tables.
- Keep JS functional if GSAP fails to load.

## Non-goals / anti-goals

- No React/Vue/Svelte, Vite, bundler, or npm dependency in the repo.
- No eighth section, console, editor, terminal, or file mutation controls.
- No changes to Tauri commands, DB queries, approval wording/hash, recovery flow, or safety rules SF-01..SF-17.
- No external network requests, fonts, CDNs, or telemetry.
- Do not weaken existing UI tests.

## Constraints

- `crates/ifm-ui` has `#![forbid(unsafe_code)]`; must never import `ifm-platform`, `ifm-store`, or `std::fs` at runtime.
- `crates/ifm-ui/Cargo.toml` must remain free of `ifm-platform`/`ifm-store`.
- `index.html` must keep exactly 7 `.nav-btn` and 7 `.section-panel` elements with canonical titles.
- Must keep `"This will move files. Review the plan."`, `approval-plan-hash`, and `id="recovery-banner"` / `recovery_required` behavior.
- CSP stays `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:;`.

## Approaches considered

1. **Vite + React/Svelte + GSAP from npm** — richer component model, but adds Node toolchain/build step, conflicts with the documented "plain HTML/CSS/JS, no frontend build step" rule, and requires rewiring Tauri asset embedding. Rejected.
2. **Vanilla HTML/CSS/JS with hand-rolled CSS animations** — no new asset, but explicitly ignores the GSAP request and yields weaker choreography. Rejected.
3. **Vanilla HTML/CSS/JS + vendored GSAP 3 core (chosen)** — zero build-step change; Tauri embeds `ui/vendor/gsap.min.js` at compile time; CSP-safe; minimal diff; works offline. Chosen.

## Design decisions

- **Asset integration:** vendor `dist/gsap.min.js` from the official `gsap` package with its license text in `ui/vendor/`. Add `cargo:rerun-if-changed` entries for `ui/` files in `crates/ifm-ui/build.rs` so edits re-embed in the Rust build.
- **Visual system:** preserve dark developer-tool feel but quiet it: `#0b0e14` background, `#10141d` / `#151b27` surfaces, `rgba(255,255,255,.07)` borders, `#e8edf6` text, `#8d9ab1` muted, `#5b8cff` accent, semantic ok/warn/danger colors. System font stack starting with `"Segoe UI Variable Text", "Segoe UI"`. Radius 10–12px.
- **Layout:** 228px sidebar with brand mark, inline SVG icons + canonical section labels, sliding active indicator, footer with status dot and "Local-only · Dry-run default" badge. Main area max-width ~1320px, padded 28–32px.
- **Motion (GSAP):** shared `prefers-reduced-motion` check and guarded `gsap` helper; use transforms/opacity only, durations 0.18–0.35s, short staggers capped so 50-row tables stay snappy. Kill overlapping tweens with `overwrite: "auto"`. Toast uses visibility/opacity instead of display snap.
- **Sections:** existing markup/IDs preserved; add per-row empty-state cells in `app.js`; active nav indicator moved with GSAP; section switch animates the new panel in.
- **Dialog:** keep native `<dialog>`; animate card + backdrop on open; keep cancel/confirm behavior and warning content.
- **Tests:** keep the 4 existing Rust tests; add a test asserting local vendored GSAP reference, no external script URLs, and CSP unchanged. Verify in a real browser with a mocked Tauri bridge (Playwright where available) for layout, animation behavior, and zero console errors.

## What is left to the builder

- Exact GSAP version pin and vendoring procedure (fetch official `gsap` package; record version in `ui/vendor/README.md`).
- Concrete CSS values/token names as long as the visual direction holds.
- Whether to animate the graph (optional, simple opacity/scale fade only).
- Adding `cargo:rerun-if-changed` file list in `build.rs` without violating clippy rules.
