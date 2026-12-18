# Simplified One-Click Organizer UI — Design

**Date:** 2026-12-18
**Status:** Proposed — awaiting approval

## Intent

The current UI exposes engine vocabulary and dense technical panels before answering the questions a person actually has:

1. What is about to happen?
2. Will this work — did it work, and did files actually move?
3. Which files stay untouched, especially project and dependency files?
4. Can I simply click one button and watch it happen safely?

The redesign keeps the ASCII dot-matrix visual language, Tauri v2 + plain HTML/CSS/JS architecture, and every safety rule unchanged. It restructures the information architecture around a plain-language **Organizer Home** with one primary action, a persistent truthful result, and a live per-file moving view. The other six sections become optional audit/detail views instead of competing dashboards.

## Goals

- Make **Overview** an Organizer Home that answers "what is happening / what will happen / did it work" at a glance.
- Provide one primary `Organize Files` action on Home:
  1. Scans and builds a fresh plan (read-only).
  2. Shows the mandatory approval dialog when files can move.
  3. Approves and moves only after explicit confirmation.
  4. Shows real, per-file progress from the engine journal while moving.
  5. Leaves a persistent, plain-language result until the next action.
- Clearly separate each file's outcome in human language:
  - **Will move / Moving / Moved**
  - **Stayed untouched** (project members, dependency targets, protected, locked, links, cloud-only)
  - **Needs your review** (not moved)
  - **Duplicate — report only** (not moved)
- Make dependency and project-member files visibly marked as kept/untouched wherever they appear; never offer a move control for them.
- Preserve all existing safety invariants, approvals, recovery behavior, identifiers required by tests, seven sections, and local-only CSP constraints.

## Non-goals / Anti-goals

- Do not change classification, planning, executor, rollback, recovery, safety rules SF-01..SF-17, transaction/plan states, or file mutation behavior.
- Do not weaken the mandatory approval dialog, add `allowHighRisk`, auto-confirm, auto-run on startup, background watchers, or silent retries.
- Do not add a Node build step, frontend framework, external CDN/fonts/images, or telemetry.
- Do not fake progress. Never show a file as moved until engine state confirms it.
- Do not add drag/drop move controls, a file editor, terminal, or arbitrary command runner.
- Do not add live WebSocket/file-system watchers or event streaming; live view uses read-only journal snapshots plus the in-flight apply call.
- Do not delete or stage pre-existing uncommitted/untracked repository files.

## Constraints

- Tauri v2, plain HTML/CSS/JS, local vendored GSAP 3.15.1, CSP `script-src 'self'` (no `unsafe-eval`).
- Exactly seven sections, canonical titles: Overview, File Inventory, Project Detection, Dependency Graph, Organization Plan, Execution History, Settings.
- UI production code never imports `ifm-platform`/`ifm-store`, never calls `std::fs::`, and never mutates files directly. All work goes through Tauri commands off the UI thread.
- Keep existing required identifiers/contracts: approval phrase `This will move files. Review the plan.`, `approval-dialog`, `approval-plan-hash`, `approval-move-count`, `approval-risk-summary`, `recovery-banner`, `recovery_required` handling, six recovery states (`ROLLBACK_REQUIRED`, `PARTIAL_ROLLBACK`, `AMBIGUOUS` handling/banner), seven `.nav-icon` elements, `#ascii-art`, pixel stage IDs, and reduced-motion/no-GSAP static fallbacks.
- Existing CSS layout invariants stay: `body` flex column overflow hidden; `.app-shell` flex:1 + min-height:0; `.sidebar` height:100%; `.content` overflow-y:auto.
- Preserve existing review queue resolve, history inspect/verify/rollback, settings/doctor, graph fallback, refresh, and manual plan controls unless simplified as secondary details.
- Keep all assets local and self-hosted; no engine schema changes or new mutation primitives.

## Approaches Considered

1. **One-click Organizer Home (chosen)** — Overview becomes the clear primary surface with one Organize CTA, plain outcome tiles, kept-untouched annotations, persistent result, and live per-file activity. The existing six detail sections remain available as drill-downs. Best balance of immediate simplicity and retained auditability.
2. **Guided full-screen wizard** — Step-by-step Set up → Scan → Preview → Confirm → Move. Very easy for a first run, but adds clicks for every repeat use and hides the ongoing state behind wizard steps. Rejected for daily friction.
3. **Keep current architecture, add tooltips and prettier cards** — Lowest risk, but does not solve the core confusion: raw counts/pixel stages still lead, there is no single clear action or persistent did-it-work summary, and the user must mentally translate status codes. Rejected because it does not meet the request.

## Design

### 1. Organizer Home (Overview)

Hierarchy, from top to bottom:

1. **State headline** in plain language, driven by existing data:
   - `Needs setup` — no config.
   - `Ready to organize` — configured; no scan/plan yet or previous run idle.
   - `Needs attention` — recovery required.
   - `What will happen` — a plan is ready.
   - `Moving files…` / `Scanning files…` — active work.
   - `Done` — completed with result.
2. **One primary action**: `[ Organize Files ]` (or `[ Set Up Folders ]` when unconfigured, opening Settings). Secondary `Refresh` stays subtle. AI options move out of Overview into Settings under optional local AI.
   - Helper copy: "Scans your folders, checks what is safe, and shows you the plan before anything moves."
3. **Outcome summary tiles** (four plain groups, replacing the prominence of raw breakdown cards):
   - `Will move` / `Moved` (plan MOVE count; label follows plan status)
   - `Kept untouched` (PROTECT count; helper "Projects and dependencies stay in place")
   - `Needs review` (REVIEW count; helper "Nothing moves until you decide")
   - `Duplicates` (DUPLICATE count; helper "Report only — not moved")
   If no plan/scan exists, tiles show `—` with one short hint instead of misleading zeros.
4. **Kept untouched panel**: grouped by reason (project files, dependency files, protected/linked/cloud/locked), each row marked `[KEPT]` with the plain reason and source path. Show a bounded preview plus a link to view all in Plan/Inventory. These rows have no move controls.
5. **Persistent result panel** (role=status, visible until next action): says exactly what happened — `Moved N files`, `Nothing needed to move`, `Canceled — no files moved`, `Could not start — no files moved`, or `Needs attention — check what happened` with error/recovery context and a link to Execution History.
   - Within a session it persists across tab switches and Refresh; only starting a new Organize clears it.
   - After a relaunch, Home hydrates a "Last run" summary from the stored overview, latest plan, and newest matching history transaction/progress snapshot (read-only), so "did it work?" remains answerable. If no stored outcome exists, show `Ready to organize`.
6. **Live activity panel** (collapsible/normal only during active work and immediately after):
   - Scan phase: existing `#scan-stage` pixel matrix, label like `Scanning files and checking projects…`; indeterminate (no invented percent).
   - Move phase: `#exec-stage` pixel matrix plus a `Moving files` list with one row per MOVE plan item: source filename/path → target folder, and a status badge.
   - Status badges come only from engine state: `Waiting`, `Moving…`, `Checking…`, `Moved`, `Failed`, `Restored`, `Skipped`, `Needs check`.
   - Summary count uses real states (`3 of 12 moved`) and is derived from operation states; no fake ETA or byte percentages.
7. **Technical details** (collapsed `<details>`): existing raw status breakdown and drive/env diagnostics remain available without dominating Home. Settings also shows system health/diagnostics.

If recovery is active, the persistent recovery banner remains at the top; the Organize CTA is disabled and replaced by `Review recovery` leading to Execution History.

### 2. One-Click Flow and State Machine

States for the Home action: `idle → preparing (scan/analyze/plan) → awaiting-confirmation → approving → moving → done | canceled | nothing-to-move | failed`.

- **Click Organize Files**
  - Ignore if busy/recovery active. If unconfigured, route to Settings.
  - Mark organizer busy (disable primary action), clear prior result display, activate scan pixel stage, call existing `cmd_run_analysis` (using Settings' optional AI selection; default off). No mutation happens here.
  - On success: refresh overview and load the new plan's items/summary (existing `cmd_load_plan`).
- **Recovery classification while this UI owns an active transaction**
  - `query::status`/`cmd_overview` classifies `EXECUTING` transactions as recovery-required. The organizer only starts when overview initially reports no recovery and holds its own active state while scanning/approving/moving.
  - While the organizer is busy, Home renders its live state and does **not** call `cmd_overview` (Refresh and nav-triggered overview loads are skipped or deferred). Own in-flight `EXECUTING` work must never flip Home into `Needs attention` or show a recovery banner.
  - Once the apply promise settles (success or failure), Home always refreshes overview/history. Any real `ROLLBACK_REQUIRED`/`PARTIAL_ROLLBACK`/`AMBIGUOUS` (or still-active orphaned transaction) then appears truthfully via the persistent recovery banner and disables Organize.
- **Zero MOVE items**
  - Do not call approve or apply; do not show confirmation dialog; stop scan stage as complete.
  - Persistent result: `Nothing needs to move — everything is safe or kept untouched`, with counts for kept/review/duplicates. Review queue remains available for manual review items.
- **MOVE items > 0**
  - Stop scan stage complete, populate the existing approval dialog with:
    - Plan ID, full plan hash (wrapped), move count, risk summary, exact phrase `This will move files. Review the plan.`
    - Plain safety lines: `N files will stay untouched (projects, dependencies, protected files).` and `Nothing is deleted or overwritten.`
  - Cancel/Escape closes dialog without calling `cmd_approve_plan` or `cmd_apply_plan`; set persistent result `Canceled — no files moved.` and keep the READY plan available for audit; refresh Home.
  - Confirm: call existing `cmd_approve_plan`; on failure stop with `Not started — no files moved` + actual error, refresh.
  - On approval, close dialog, begin move phase: capture baseline transaction IDs for the plan, render all MOVE items as `Waiting`, start exec pixel stage, then call existing `cmd_apply_plan` with `execute: true`, `allowHighRisk: false`.
- **While `cmd_apply_plan` is pending**
  - Discover the new transaction for this plan (new ID versus baseline) and poll the new lightweight read-only progress command (see §4), not filesystem-checking status.
  - Poll cadence ~400 ms with a single in-flight request; pause polling when document hidden and resume when visible; never stack overlapping timers. Stop polling in `finally`.
  - Map real operation states to badges; rows update only from returned snapshots. Fast executions may finish before the first poll: use the apply response plus one final progress snapshot to populate final statuses.
- **Apply resolves successfully**
  - Confirm transaction/ops are verified/committed from the returned state/snapshot, refresh overview, plans, history; stop exec stage complete.
  - Persistent result: `Moved N files` (where N is engine-returned moved count); every affected row shows `Moved`.
- **Apply/approve fails**
  - Stop exec stage error, refresh overview, plans, and history; discover any created transaction and load its progress.
  - If no transaction exists for this plan: `Not started — no files moved` with error.
  - If a transaction exists: show its actual states and `Needs attention — check what happened`; existing recovery banner appears when overview reports recovery states, linking to History.
  - If result cannot be confirmed (IPC/read failure): `Result unknown — check Execution History before retrying.` Never claim success or no-move without evidence. No automatic retry.
- **Concurrent/navigation behavior**
  - The Organizer Home flow is the single execution controller; no second manual apply path exists in the UI. A run cannot start twice.
  - Switching sections while busy does not lose live state; sidebar status and status dot reflect active scan/moving. Returning to Overview shows the current live panel/result. No polling continues after completion.

### 3. Plain-Language Outcomes and Marking

Map engine plan items to human labels consistently across Home, Plan, Inventory, History:

| Engine action / reason | Human label | Marker |
|---|---|---|
| `MOVE` | `Will move to <category/folder>` / `Moved to <folder>` | `[MOVE]` / `[MOVED]` |
| `PROTECT` + `project_member` | `Part of a project — left untouched` | `[KEPT]` |
| `PROTECT` + `dependency_target` | `Needed by a project — left untouched` | `[KEPT]` |
| `PROTECT` + `reparse_point` | `Link or junction — left untouched` | `[KEPT]` |
| `PROTECT` + `cloud_or_offline` | `Cloud-only or offline — left untouched` | `[KEPT]` |
| `PROTECT` + `protected_file` / `locked` / other | `Protected or locked — left untouched` | `[KEPT]` |
| `REVIEW` | `Needs your review — not moved` | `[REVIEW]` |
| `DUPLICATE` | `Duplicate — report only, not moved` | `[DUP]` |

- Unknown/unmapped values fall back to `Kept for safety — not moved` / `Needs review — not moved`; never assume movable.
- Plan tab groups items into **Will move**, **Stayed untouched** (with reason groups; project/dependency emphasized with `[KEPT]`), **Needs your review**, **Duplicates — not moved**; technical rule/risk details stay available in secondary details.
- Inventory statuses/filter labels are translated to the same human groups while keeping backend status values intact.
- History translates transaction states (`COMMITTED` → `Moved`, `ROLLBACK_REQUIRED`/`PARTIAL_ROLLBACK` → `Needs recovery`, `ROLLED_BACK` → `Restored`, etc.) and shows per-operation statuses from the journal; existing inspect/verify/rollback controls stay.

### 4. Read-Only Live Progress Query (minimal backend addition)

Polling existing `cmd_tx_status` calls `verify_tx_read_only`, which stats two filesystem paths per operation on every poll. That can be costly for large executions and slow/removable drives. Add one read-only engine query and Tauri command:

```
engine::query::tx_progress(conn, tx_id) -> {
  tx_id, plan_id, state,
  operations: [{ seq, state, op_type, src_path, dst_path }]
}
```

- Pure SQLite SELECT from transactions and transaction_operations; no filesystem checks, no mutations, no schema changes.
- Tauri `cmd_tx_progress` wraps it via existing `run_engine`/spawn_blocking pattern.
- Existing `cmd_tx_status` / History inspect/verify remain untouched.
- UI uses `cmd_history` only until the new tx ID appears, then `cmd_tx_progress` for lightweight updates. Final truth still comes from `cmd_apply_plan` response plus final overview/history refresh.
- Tests cover read-only output and prove no mutation/fs imports are introduced into the UI crate.

### 5. Other Sections (progressive disclosure)

All seven sections remain; Overview is primary.

- **File Inventory**: keep search/filter/pagination; render plain outcome statuses/markers and reasons; technical category/rule/confidence in secondary display; dependency/project files clearly `[KEPT]`.
- **Project Detection**: add one plain summary line ("N projects found; their files are left untouched") above the existing table.
- **Dependency Graph**: preserve graph rendering/fallback; add plain explanation ("Project files and their dependencies stay together — never moved individually").
- **Organization Plan**: a read-only review/audit view. Show grouped human outcomes, kept/protected items (dependency/project marked `[KEPT]`), review queue with resolve controls, and technical plan items/details. Keep a plan selector to inspect existing plans; remove the competing manual Approve/Preview/Execute/Rebuild buttons so all moving goes through Organizer Home's single confirmation and live result flow. Engine/Tauri commands stay registered for CLI and compatibility.
- **Execution History**: keep transaction table + detail + verify/rollback; translate states; emphasize live/recovery outcomes; link back to Home when clean.
- **Settings**: Folders (scan roots/target, save), optional local AI (moved checkbox `#chk-use-ai`, model, test; session-only as today, not persisted by Save), System diagnostics (doctor, drives/env/GPU/Ollama info). Keep existing IDs where practical.

### 6. Visual / Motion / Accessibility

- Preserve ASCII dot-matrix theme: dark dot-grid background, bracket labels, monospace chrome, lime accent, `[KEPT]`/`[MOVE]`/`[REVIEW]`/`[DUP]` tags, corner-tick frames, local GSAP reveals.
- One accent CTA (`Organize Files`); danger/warning reserved for failures/recovery; color is never the only signal.
- Existing pixel matrices become purposeful activity indicators: Scan Matrix during prepare, Execution Matrix during moving; active-only animations, cleaned up on stop.
- Respect `prefers-reduced-motion` and missing GSAP: all content/rows/result panels remain immediately visible and usable; no continuous animation loops except pre-existing reduced-motion-disabled pulse/caret.
- Semantic labels: live activity/result panel uses `role="status"`/`aria-live="polite"`; decorative ASCII art/pixel grids are `aria-hidden`; buttons are real `<button type="button">`; keyboard navigation and `:focus-visible` preserved; narrow 960px window has no horizontal overflow and recovery banner never hides sidebar/footer/actions.

### 7. Testing and Verification

- Engine tests for `tx_progress`: returns tx/operations without filesystem access/mutation; error for missing tx; no change to existing verify/history.
- UI Rust contract tests (extend existing static tests, keeping all required assertions): 7 sections/titles, no mutation imports, exact approval phrase/IDs/hash/move count/risk summary, recovery banner/strings, reduced-motion/no-GSAP guards, vendored GSAP/CSP, Home `btn-organize`, outcome labels/markers for dependency/project kept reasons, `cmd_tx_progress` command wiring, layout invariants.
- Headless Playwright smoke (temp only, mocked `window.__TAURI__`, real local CSP header):
  - Configured mixed plan (MOVE + PROTECT project/dependency/reparse/locked + REVIEW + DUPLICATE): Organize triggers scan stage -> dialog shows exact phrase/hash/count/risk + kept counts -> Cancel calls no approve/apply and result says canceled/nothing moved.
  - Confirm path: deferred `cmd_apply_plan`; mock history discovers tx; progress snapshots transition PENDING→IN_PROGRESS→APPLIED→VERIFIED; UI rows update Waiting→Moving→Checking→Moved; no optimistic success before snapshots; final result shows moved count and overview refreshes.
  - Failure path (partial/failed tx) shows error/recovery banner/link, never success; result-unknown path never claims success; zero-move path skips dialog/apply; missing config routes to Settings; recovery-active Home disables Organize.
  - Reduced-motion, missing-GSAP, 960px/recovery banner, keyboard focus, and all seven sections still work; screenshots inspected for clarity/contrast/overflow.
- Full gates: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --quiet`, `cargo build -p ifm-ui --quiet`, `node --check` on UI scripts, smoke tests. Use only synthetic temp fixtures; never move real user files.

## Decisions Left to the Builder

- Exact DOM structure/classes and copy within the semantics above (while keeping required IDs/tests).
- Polling constants (around 350–500 ms), snapshot diffing, and helper function names.
- How much of the existing technical tables to keep above the fold vs inside `<details>` in Plan/Overview.
- Whether to style existing `.stat-*` cards as the new outcome tiles or add new organizer-specific IDs that reuse the same data.

## Design Calls Made (please check these)

1. **One-click still confirms before moving** — `Organize Files` prepares a fresh read-only plan, then the existing mandatory approval dialog appears before `cmd_approve_plan` + `cmd_apply_plan`. Zero-move plans skip the dialog and apply.
2. **Plan tab is read-only review/audit** — no competing manual Approve/Preview/Execute buttons; all moves flow through Home's single controller, dialog, live view, and result. (CLI/Tauri commands remain available.)
3. **Own active execution is not "recovery"** — while Organize is busy, Home does not call `cmd_overview`; real recovery is evaluated after the apply promise settles. Starting Organize is blocked whenever overview reports recovery.
4. **Last result survives relaunch via read-only hydration** — Overview reconstructs the latest outcome from stored overview/plan/history/progress; session result clears only when a new Organize starts.
5. **Optional AI is session-only** — checkbox/model move to Settings and keep current session-only behavior; no new settings persistence. Default remains off.
6. **Small backend addition is read-only only** — `query::tx_progress` / `cmd_tx_progress` supplies lightweight live per-file states without filesystem stats or mutations.
