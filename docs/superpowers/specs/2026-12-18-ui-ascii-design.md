# ASCII / Dot-Matrix Editorial UI — Design

Date: 2026-12-18
Status: proposed

## Intent

Make `ifm-ui` visibly "ASCII-coded" in the spirit of the two references: monochrome dot-matrix art on near-black (reference 1) and a dark, wireframe-ASCII interface with a single phosphor accent (reference 2). Keep it a calm, minimal review-and-approve tool — not a terminal emulator, editor, or noisy CRT.

## Approaches considered

1. **Dot-matrix editorial (chosen):** near-black monochrome shell, chalk-white dot-matrix ASCII artwork, hairline ASCII frames, monospace chrome/metadata, one restrained phosphor-lime accent. Preserves current layout, density, and readability.
2. **Full terminal mode:** uppercase monospace everywhere, box-drawing frames, dense scanline/glyph textures, green-on-black CRT. Strongest ASCII conversion, but more visual noise and worse scanning for dense tables.
3. **Light halftone print:** paper-white/grey canvas with black dot-matrix art and editorial type, closest to reference 1 but a hard break from the desktop app's dark review surface.

## Direction

### Palette and type

- Near-black ink canvas with a faint 18px dot-grid; elevated panels remain slightly lighter than the background so table text stays readable.
- Chalk-white primary text, warm grey-green muted/faint text with AA contrast (raise the current faint token instead of adding low-contrast micro text).
- One accent: phosphor lime (`#c8f56a`) for active navigation, focus, primary buttons, corner ticks, and highlights. Semantic danger/warning/success colors stay distinct and readable.
- Body prose stays in a clean UI sans; headings, navigation, buttons, inputs, labels, badges, table headers, status, and file paths use local monospace (`Cascadia Code`/`Consolas` stack). Micro-labels are uppercase with slight tracking.

### ASCII-coded surface

- Square-ish 2px corners and 1px hairline borders replace rounded cards; cards/panels carry small lime corner ticks. Section headings get a `> ` terminal prefix; panel headings and labels use `//` / `[ ]` bracket motifs.
- Sidebar brand becomes a bracketed `[ifm]` mono mark, nav icons become compact ASCII bracket glyphs (preserving the 7 `.nav-icon` hooks), nav indicator becomes a lime outline/left rail, and status dot becomes a square signal instead of a glowing circle.
- A compact decorative dot-matrix ASCII art piece sits in the sidebar free space (hidden on short viewports), generated from a deterministic character grid with light -> dense glyph shading. It is `aria-hidden` and has no interaction.
- Tables keep their sticky headers and structure, restyled as terminal printout: uppercase mono headers, subtle dotted row rules, lime-tinted hover, bracketed square badges, and monospace `// ...` empty states.
- Recovery banner, toast, and approval dialog keep all mandatory copy/IDs but adopt the same hairline/bracket language; warnings remain prominent and semantic.

### Motion (GSAP, local only)

- Keep the vendored GSAP 3.15.1 core and all existing `motionOk()` / reduced-motion / no-GSAP guards.
- Art reveal: stagger dot/character weights on Overview init; panel switch uses a quick terminal-style clip/translate reveal; table rows keep a short stagger; toast and approval dialog use the existing guarded motion.
- Add at most one restrained blinking ASCII caret in brand/caption CSS, disabled under `prefers-reduced-motion`. No continuous canvas/animation loop.
- Without GSAP or with reduced motion, the art, panels, rows, dialog, and toast render immediately and visibly.

## Constraints

- No changes to Tauri commands, engine/store/platform/AI crates, safety rules SF-01..SF-17, plan/transaction states, or the 7-section UI architecture.
- Preserve all existing IDs, class hooks, approval phrase/hash dialog, recovery banner behavior, and no-mutation UI rules.
- No Node build step, no external fonts/images/CDNs, no new dependencies; scripts stay local and CSP-compatible (`script-src 'self'`).
- Do not commit or alter pre-existing dirty/untracked workspace files outside the named UI paths.
- Keep tables paginated/scrollable, keyboard/focus navigation intact, and decorative art out of the accessibility tree.

## Verification

- Add/update Rust UI tests in `crates/ifm-ui/src/main.rs` pinning the ASCII hooks, local-only script/asset set, and reduced-motion CSS.
- Temp Playwright smoke with the existing CSP and mocked Tauri fixtures: full/empty data, 1280x840 and 960x640, all 7 sections, dialog/toast, reduced motion, missing GSAP, contrast/layout screenshots to inspect.
- Workspace gates: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo build -p ifm-ui`.

## Addendum: pixelized scan and execution motion (2026-12-18)

Requested after initial direction: animate scanning and execution with a pixelized visual language, informed by Pinterest inspiration (circular scanning HUDs, reacting pixel grids, retro pixel loading bars, terminal scan sweeps).

- **Overview — Scan Matrix:** a compact panel with a generated pixel grid, segmented pixel progress strip, and sweep beam. Idle is quiet/static; while `cmd_run_analysis` is pending, cells pulse in a stepped wave and the beam sweeps across; the live status label reports `Scanning files...`, then `Scan complete` or `Scan failed`. Uses only the existing `Run Analysis & Build Plan` action; no new command.
- **Plan — Execution Matrix:** the same visual component placed above Plan Items. Idle static; while `cmd_apply_plan` with `execute: true` is pending, cells ripple in a stepped wave and the beam sweeps; the live status label reports `Executing journaled moves...`, then `Execution verified` or `Execution failed`. Dry-run preview and approval do not trigger it. Existing confirmation dialog, approval hash, and safety flow are unchanged.
- Grids are generated with plain DOM (`span.pixel-cell`, `span.pixel-tick`) and animated only while active via local GSAP timelines; no new dependencies and no continuous idle animations. Under `prefers-reduced-motion` or missing GSAP, stages show a static highlighted grid/bar and state label changes with no tweens or beam motion.
- Labels use `role="status" aria-live="polite"`; decorative grids, beams, and ticks are `aria-hidden="true"`. Colors use existing lime/warn/danger tokens; no external assets.
- Rust tests pin stage IDs/hooks/CSS and motion guards; temp Playwright smoke asserts active scan/execution states, completion/error labels, reduced-motion/no-GSAP fallback, and screenshots.
