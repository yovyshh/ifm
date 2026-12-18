# Simplified One-Click Organizer UI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Restructure `ifm-ui` into a plain-language Organizer Home with one primary Organize action, truthful per-file outcomes, kept-untouched dependency/project marking, a persistent did-it-work result, and live per-file move progress while preserving all engine safety rules.

**Architecture:** UI-only reorganization in Tauri v2 + plain HTML/CSS/JS, plus one read-only engine query (`query::tx_progress` / `cmd_tx_progress`) for lightweight live operation states. Home owns the single scan → mandatory approval dialog → approve → apply flow; Plan tab becomes read-only review/audit; all 7 sections and existing safety contracts stay intact.

**Tech Stack:** Rust (edition 2024), Tauri v2, SQLite WAL via existing ifm-store/ifm-engine, plain HTML/CSS/JS, locally vendored GSAP 3.15.1, `cargo test`, temp Playwright + Chromium for smoke verification.

**Spec:** `docs/superpowers/specs/2026-12-18-ui-simplified-organizer-design.md`

## Global Constraints

- Base branch/state: work on current `main` at `0062c06` plus only this plan's path-scoped commits; NEVER stage/reset/delete pre-existing modified or untracked files (`AGENTS.md`, `Cargo.toml`, `Cargo.lock`, modified `crates/ifm-*` files, `crates/ifm-ui/Cargo.toml`, `tauri.conf.json`, `capabilities/`, `gen/`, `icons/`, `graphify-out/`, `packaging/`, `session-*.md`). Stage explicit paths only; never `git add -A`.
- UI architecture law: Tauri v2, plain HTML/CSS/JS, no Node build step, local vendored GSAP only, CSP stays `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:;` (no `unsafe-eval`), no CDN/external fonts/images.
- Exactly 7 sections with canonical titles: Overview, File Inventory, Project Detection, Dependency Graph, Organization Plan, Execution History, Settings. Preserve required IDs/hooks: 7 `.nav-btn`, 7 `.nav-icon`, `#ascii-art`, `#nav-indicator`, `#status-dot`, `#recovery-banner`, `#recovery-banner-text`, `#btn-go-recovery`, `#scan-stage`/`#scan-grid`/`#scan-stage-label`/`#scan-progress`, `#exec-stage`/`#exec-grid`/`#exec-stage-label`/`#exec-progress`, `#approval-dialog`, `#approval-plan-id`, `#approval-plan-hash`, `#approval-move-count`, `#approval-risk-summary`, `#btn-cancel-approve`, `#btn-confirm-approve`, exact phrase `This will move files. Review the plan.`, and all existing hidden stat/technical IDs (`stat-files`, `stat-bytes`, `stat-projects`, `stat-edges`, `stat-review`, `stat-plan-status`, `stat-plan-id`, `overview-status-breakdown`, `overview-env`).
- UI production code must never import `ifm-platform`/`ifm-store` or call `std::fs::`; all work through Tauri commands off the UI thread. No changes to classification, planner, executor, rollback, recovery, schemas, plan/transaction states, safety rules SF-01..SF-17, or `allowHighRisk` (always `false` from UI).
- Core CSS invariants stay: `body` flex column/overflow hidden; `.app-shell` `flex: 1` + `min-height: 0`; `.sidebar` `height: 100%` (no `100vh`/sticky); `.content` `overflow-y: auto`; `prefers-reduced-motion: reduce` disables animations/transitions/beam/blink; missing GSAP and reduced motion must leave all panels/rows/results visible with static fallbacks.
- Approval and recovery rules stay: explicit dialog with hash/move count/risk summary; no auto-apply/startup mutation/watchers; persistent recovery banner for `ROLLBACK_REQUIRED`/`PARTIAL_ROLLBACK`/`AMBIGUOUS`; own in-flight `EXECUTING` transaction must not be mislabeled as recovery while Organize is busy (do not call `cmd_overview` while busy; evaluate after apply settles).
- Use synthetic temp fixtures only (`%LOCALAPPDATA%\Temp\opencode\ui-check`); never run real user-file moves.

## Review Focus

1. **Stale/foreign transactions during apply:** only a new transaction for the current plan (not in baseline IDs) drives the live move view; old historical tx rows must not display as live progress or produce fake success.
2. **Overview refresh during own `EXECUTING`:** navigating to Overview or pressing Refresh while busy must keep the live `Moving files…` state instead of triggering `cmd_overview` and falsely showing the recovery banner/disabled Organize; after apply fails or settles, real recovery from overview must appear.
3. **Cancel/Escape/double-click/navigation:** canceling or pressing Escape in the dialog must call neither `cmd_approve_plan` nor `cmd_apply_plan`; rapid double-click cannot start two scans/applies; switching tabs while moving preserves live state/timers.
4. **Zero-move/unconfigured/recovery/reload states:** zero MOVE items skip dialog/approve/apply and show "Nothing needs to move"; missing config shows Set Up Folders and routes to Settings; active recovery disables Organize; relaunch hydrates a truthful last-run result without auto-applying.
5. **Reduced-motion/no-GSAP/narrow recovery layouts:** with 960×640, long paths/hashes, and recovery banner, no horizontal page overflow and all text/actions/rows/results remain visible and usable without animation.

---

### Task 1: Read-only live transaction progress query and Tauri command

**Files:**
- Modify: `crates/ifm-engine/src/query.rs`
- Modify: `crates/ifm-engine/tests/pipeline.rs`
- Modify: `crates/ifm-ui/src/main.rs`
- Test: `crates/ifm-engine/tests/pipeline.rs`, `crates/ifm-ui/src/main.rs` tests

**Interfaces:**
- Produces: `ifm_engine::query::tx_progress(conn: &Connection, tx_id: &str) -> Result<serde_json::Value, AppError>`
- Produces JSON shape: `{ tx_id: string, plan_id: string, state: string, operations: [{ seq: i64, state: string, op_type: string, src_path: string, dst_path: string }] }`
- Produces Tauri command `cmd_tx_progress(state: State<'_, AppState>, tx_id: String) -> Result<Value, String>` and invoke name `cmd_tx_progress` with argument `{ txId }`.
- Consumes existing `transactions(id, plan_id, state, ...)` and `transaction_operations(tx_id, seq, state, op_type, src_path, dst_path)` tables; no file-system calls.

- [ ] **Step 1: Write failing engine + UI command tests**

In `crates/ifm-engine/tests/pipeline.rs` add:
```rust
#[test]
fn tx_progress_reads_journal_without_filesystem_stats() {
    let f = make_fixture("progress");
    let (plan_id, _scan, _info) = prepare_plan(&f);
    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    let applied = ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap();
    let tx_id = applied["tx_id"].as_str().unwrap();
    let moved = applied["moved"].as_u64().unwrap() as usize;
    let progress = ifm_engine::query::tx_progress(&f.conn, tx_id).unwrap();
    assert_eq!(progress["tx_id"], tx_id);
    assert_eq!(progress["plan_id"], plan_id);
    assert_eq!(progress["state"], "COMMITTED");
    let ops = progress["operations"].as_array().unwrap();
    assert_eq!(ops.len(), moved);
    for op in ops {
        assert!(op.get("seq").is_some());
        assert_eq!(op["state"], "VERIFIED");
        assert!(op.get("op_type").is_some());
        assert!(op.get("src_path").is_some());
        assert!(op.get("dst_path").is_some());
        assert!(op.get("src_exists").is_none());
        assert!(op.get("dst_exists").is_none());
    }
    assert!(ifm_engine::query::tx_progress(&f.conn, "tx_missing").is_err());
}
```
In `crates/ifm-ui/src/main.rs` tests module add:
```rust
#[test]
fn test_ui_tx_progress_command_is_registered() {
    let prod = MAIN_RS.split("#[cfg(test)]").next().unwrap_or(MAIN_RS);
    assert!(prod.contains("async fn cmd_tx_progress"));
    assert!(prod.contains("ifm_engine::query::tx_progress(conn, &tx_id)"));
    assert!(prod.contains("cmd_tx_progress,"));
}
```

- [ ] **Step 2: Run tests to watch them fail**

Run: `& "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-engine --test pipeline tx_progress_reads_journal_without_filesystem_stats --quiet; & "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-ui test_ui_tx_progress_command_is_registered --quiet`
Expected: FAIL — engine test fails to compile (missing `tx_progress`); UI test fails because command/registration is missing.

- [ ] **Step 3: Implement read-only query and Tauri command**

In `crates/ifm-engine/src/query.rs`, add `pub fn tx_progress(conn: &Connection, tx_id: &str) -> Result<Value, AppError>`: query `SELECT plan_id, state FROM transactions WHERE id=?1` using `.optional()`, return `AppError::not_found(format!("transaction not found: {tx_id}"))` when absent; select `seq, state, op_type, src_path, dst_path FROM transaction_operations WHERE tx_id=?1 ORDER BY seq`; return the exact JSON shape above. Do not call `recover::verify_tx_read_only`, `path_exists`, or any filesystem API; do not write audit rows or mutate anything.

In `crates/ifm-ui/src/main.rs`, add the `#[tauri::command] async fn cmd_tx_progress(...)` calling `run_engine(state.db_path.clone(), move |conn| ifm_engine::query::tx_progress(conn, &tx_id)).await`, and add `cmd_tx_progress,` to `tauri::generate_handler![...]`.

- [ ] **Step 4: Run tests to verify pass**

Run: `& "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-engine --test pipeline tx_progress_reads_journal_without_filesystem_stats --quiet; & "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-ui test_ui_tx_progress_command_is_registered --quiet; & "$env:USERPROFILE\.cargo\bin\cargo.exe" fmt --all -- --check; & "$env:USERPROFILE\.cargo\bin\cargo.exe" clippy -p ifm-engine -p ifm-ui --all-targets -- -D warnings`
Expected: PASS/exit 0 for both tests and format/clippy.

- [ ] **Step 5: Commit (explicit paths only)**

```powershell
git add -- crates/ifm-engine/src/query.rs crates/ifm-engine/tests/pipeline.rs crates/ifm-ui/src/main.rs
git commit -m "feat(engine): add read-only transaction progress query" -- crates/ifm-engine/src/query.rs crates/ifm-engine/tests/pipeline.rs crates/ifm-ui/src/main.rs
```

---

### Task 2: Organizer Home markup, read-only Plan view, and ASCII-theme CSS

**Files:**
- Modify: `crates/ifm-ui/ui/index.html`
- Modify: `crates/ifm-ui/ui/styles.css`
- Modify: `crates/ifm-ui/src/main.rs`
- Test: `crates/ifm-ui/src/main.rs` tests module

**Interfaces:**
- Produces HTML IDs consumed by Task 3 JS: `btn-organize`, `org-headline`, `org-subcopy`, `org-result`, `org-result-title`, `org-result-detail`, `org-result-action`, `org-stat-move`, `org-stat-keep`, `org-stat-review`, `org-stat-duplicate`, `org-stat-move-label`, `org-kept-list`, `org-activity`, `moving-panel`, `moving-summary`, `moving-tbody`, `btn-org-recovery`, `plan-outcomes`, `approval-kept-count`.
- Produces CSS class hooks: `.organizer-hero`, `.organizer-eyebrow`, `.btn-organize`, `.org-stats`, `.org-stat`, `.org-stat-value`, `.org-stat-label`, `.org-kept-panel`, `.org-kept-list`, `.org-kept-item`, `.org-result` + `.is-success`/`.is-error`/`.is-warn`/`.is-neutral`, `.org-activity`, `.moving-panel`, `.moving-summary`, `.move-status` + `.is-waiting`/`.is-active`/`.is-done`/`.is-error`, `.plan-group`, `.plan-group-title`, `.plan-outcome`, `.outcome-marker`.
- Keeps `#scan-stage` and `#exec-stage` markup/IDs intact (moved into `#org-activity` in Overview), moves `#chk-use-ai` to Settings, moves `#overview-env` to Settings diagnostics, keeps hidden technical stat IDs and `#overview-status-breakdown` in `<details id="overview-technical">`.

- [ ] **Step 1: Write failing markup/CSS contract test**

In `crates/ifm-ui/src/main.rs` tests add:
```rust
#[test]
fn test_ui_organizer_home_markup_and_styles() {
    let org_ids = [
        "btn-organize", "org-headline", "org-subcopy", "org-result", "org-result-title",
        "org-result-detail", "org-result-action", "org-stat-move", "org-stat-keep",
        "org-stat-review", "org-stat-duplicate", "org-stat-move-label", "org-kept-list",
        "org-activity", "moving-panel", "moving-summary", "moving-tbody", "btn-org-recovery",
        "plan-outcomes", "approval-kept-count",
    ];
    for id in org_ids {
        assert!(INDEX_HTML.contains(&format!("id=\"{id}\"")), "missing organizer id {id}");
    }
    assert!(INDEX_HTML.contains(
        "<button type=\"button\" id=\"btn-organize\" class=\"btn btn-primary btn-organize\">Organize Files</button>"
    ));
    for removed in ["btn-run-analysis", "btn-open-approve", "btn-preview-apply", "btn-execute-apply", "btn-rebuild-plan"] {
        assert!(!INDEX_HTML.contains(removed), "old manual control must be removed: {removed}");
    }
    let overview = INDEX_HTML.split("<!-- 1. Overview -->").nth(1).unwrap()
        .split("<!-- 2. File Inventory -->").next().unwrap();
    assert!(overview.contains("id=\"scan-stage\""));
    assert!(overview.contains("id=\"exec-stage\""));
    assert!(!overview.contains("chk-use-ai"));
    let settings = INDEX_HTML.split("<!-- 7. Settings -->").nth(1).unwrap();
    assert!(settings.contains("id=\"chk-use-ai\""));
    assert!(settings.contains("id=\"overview-env\""));
    assert!(INDEX_HTML.contains("id=\"approval-kept-count\""));
    assert!(INDEX_HTML.contains("Nothing is deleted or overwritten."));
    for class_or_rule in [
        ".organizer-hero", ".btn-organize", ".org-stat", ".org-result", ".org-result.is-error",
        ".moving-panel", ".move-status", ".plan-group", ".plan-outcome", ".outcome-marker",
        "prefers-reduced-motion",
    ] {
        assert!(STYLES_CSS.contains(class_or_rule), "missing organizer style hook {class_or_rule}");
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `& "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-ui test_ui_organizer_home_markup_and_styles --quiet`
Expected: FAIL on missing `id="btn-organize"`.

- [ ] **Step 3: Implement HTML restructure and CSS**

`index.html` Overview:
- Keep `<h1>Overview</h1>` canonical header with short plain subtitle. Put the hero inside `#section-overview`:
```html
<div class="organizer-hero panel">
  <div class="organizer-eyebrow">// organizer</div>
  <h2 id="org-headline">Loading…</h2>
  <p id="org-subcopy" class="muted">Checking your folders…</p>
  <div class="actions organizer-actions">
    <button type="button" id="btn-organize" class="btn btn-primary btn-organize">Organize Files</button>
    <button type="button" id="btn-org-recovery" class="btn hidden">Review recovery</button>
    <button type="button" id="btn-refresh-all" class="btn">Refresh</button>
  </div>
</div>
```
- Add outcome tiles with exact IDs/labels (`org-stat-move-label`: `Will move`; `org-stat-keep`: `Kept untouched`; `org-stat-review`: `Needs review`; `org-stat-duplicate`: `Duplicates`), `#org-result` panel (`class="panel org-result hidden"`, `role="status"`, `aria-live="polite"`) containing `#org-result-title`, `#org-result-detail`, `#org-result-action`; `#org-kept-list` panel ("Kept untouched"); `#org-activity` containing existing `#scan-stage`, `#exec-stage` and new `#moving-panel` (`hidden`) with `#moving-summary` and `#moving-tbody` table rows; keep existing technical `stat-*` IDs and `#overview-status-breakdown` inside `<details id="overview-technical" class="panel organizer-details"><summary>Technical details</summary>…</details>`.
- Remove old `#chk-use-ai` and `#btn-run-analysis` from Overview; remove old manual plan buttons (`btn-rebuild-plan`, `btn-open-approve`, `btn-preview-apply`, `btn-execute-apply`) and `#exec-stage` from Plan. Keep `#plan-select`, `#plan-summary-bar`, `#plan-outcomes` panel, technical `#plan-items-tbody` inside `<details id="plan-technical">`, and `#review-tbody` queue. Keep `#plan-items-tbody` table headers/IDs.
- Add `#chk-use-ai` checkbox into Settings optional AI panel and move `#overview-env` into Settings diagnostics panel; keep `#set-ai-model`, `#btn-test-ai`, `#btn-run-doctor`, `#settings-output`, `#set-roots`, `#set-target`, `#btn-save-settings`.
- Approval dialog: keep phrase and IDs; add row `<div><span>Staying Untouched</span><strong id="approval-kept-count">0</strong></div>` and line `Nothing is deleted or overwritten.`; keep cancel/confirm IDs.

`styles.css`:
- Preserve required layout rules/IDs and existing ASCII dot-grid theme; add compact hero panel, large `.btn-organize` (lime accent, strong focus), `.org-stats` 4-column grid collapsing appropriately, `.org-result` status variants, `.org-kept-item` rows with markers, `.moving-panel`/`.moving-summary`/`.move-status` badges, `.plan-group`/`.plan-outcome`/`.outcome-marker` styles, disclosure styling for `<details>`, and `@media (max-width: 900px)` stacking. Keep reduced-motion rules covering new transitions/animations; no new infinite animations.

- [ ] **Step 4: Run tests + format + clippy to verify pass**

Run: `& "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-ui --quiet; & "$env:USERPROFILE\.cargo\bin\cargo.exe" fmt --all -- --check; & "$env:USERPROFILE\.cargo\bin\cargo.exe" clippy -p ifm-ui --all-targets -- -D warnings`
Expected: all 14 `ifm-ui` tests pass (12 existing + Task 1 command test + this test; exit 0), fmt/clippy clean. Do not wire JS in this task.

- [ ] **Step 5: Commit (explicit paths only)**

```powershell
git add -- crates/ifm-ui/ui/index.html crates/ifm-ui/ui/styles.css crates/ifm-ui/src/main.rs
git commit -m "feat(ui): restructure organizer home and review views" -- crates/ifm-ui/ui/index.html crates/ifm-ui/ui/styles.css crates/ifm-ui/src/main.rs
```

---

### Task 3: Organizer controller, plain outcomes, hydration, and live progress

**Files:**
- Modify: `crates/ifm-ui/ui/app.js`
- Modify: `crates/ifm-ui/src/main.rs`
- Test: Rust static contract test in `crates/ifm-ui/src/main.rs`; temp Playwright smoke script (outside repo)

**Interfaces:**
- Consumes Task 1 `cmd_tx_progress({ txId })` and Task 2 DOM/CSS IDs/classes.
- Produces app.js functions (names pinned for contract test): `outcomeForItem(item)`, `humanStatus(status)`, `humanTxState(state)`, `renderOrganizerHome(data, plan)`, `renderPlanOutcomes(plan)`, `renderMovingRows(moves)`, `updateMovingRows(operations)`, `renderOrganizerResult(kind, title, detail, actionSection)`, `hydrateLastOutcome(data)`, `organizeFiles()`, `pollOrganizerProgress(plan, baselineIds)`, `stopOrganizerPolling()`, `operationLabel(state, opType)`.
- `outcomeForItem(item)` returns `{ marker, text, kind }`; exact mapping:
  - `MOVE` → marker `[MOVE]`, text `Will move to <destination folder>` (use `dst_path`; fallback `Will move`).
  - `PROTECT` + `project_member` → `[KEPT]` / `Part of a project — left untouched`.
  - `PROTECT` + `dependency_target` → `[KEPT]` / `Needed by a project — left untouched`.
  - `PROTECT` + `reparse_point` → `[KEPT]` / `Link or junction — left untouched`.
  - `PROTECT` + `cloud_or_offline` → `[KEPT]` / `Cloud-only or offline — left untouched`.
  - `PROTECT` + `locked` → `[KEPT]` / `Locked — left untouched`.
  - `PROTECT` + `protected_file`/other → `[KEPT]` / `Protected file — left untouched`.
  - `REVIEW` → `[REVIEW]` / `Needs your review — not moved`.
  - `DUPLICATE` → `[DUP]` / `Duplicate — report only, not moved`.
  - Unknown → `[KEPT]` / `Kept for safety — not moved`.
- `operationLabel(state, opType)` live badge mapping: `PENDING`/`INTENT_RECORDED` → `Waiting` (`.is-waiting`); `IN_PROGRESS` → `Moving…` (`.is-active`); `APPLIED` → `Checking…` (`.is-active`); `VERIFIED` → `Moved` (`.is-done`); `FAILED` → `Failed` (`.is-error`); `ROLLED_BACK` → `Restored`; `SKIPPED` → `Skipped`; `AMBIGUOUS` → `Needs check` (`.is-error`); other → raw state.
- Organizer state: `state.organizer = { busy, phase, plan, result, baselineTxIds, txId, progressTimer, progressInFlight, movingRows, pollError }`. `phase` one of `idle`, `preparing`, `awaiting-confirm`, `approving`, `moving`, `error`.

- [ ] **Step 1: Write failing frontend flow contract test**

In `crates/ifm-ui/src/main.rs` tests add:
```rust
#[test]
fn test_ui_organizer_flow_and_live_progress_hooks() {
    for needle in [
        "function outcomeForItem(", "function humanStatus(", "function humanTxState(",
        "function renderOrganizerHome(", "function renderPlanOutcomes(",
        "function renderMovingRows(", "function updateMovingRows(",
        "function renderOrganizerResult(", "function hydrateLastOutcome(",
        "function organizeFiles(", "function pollOrganizerProgress(",
        "function stopOrganizerPolling(", "function operationLabel(",
        "cmd_tx_progress", "allowHighRisk: false",
        "Part of a project — left untouched", "Needed by a project — left untouched",
        "[KEPT]", "Needs your review — not moved", "Duplicate — report only, not moved",
        "Not started — no files moved",
        "Result unknown — check Execution History before retrying.",
    ] {
        assert!(APP_JS.contains(needle), "missing organizer JS hook: {needle}");
    }
    for removed in ["btn-run-analysis", "btn-open-approve", "btn-rebuild-plan", "btn-preview-apply", "btn-execute-apply"] {
        assert!(!APP_JS.contains(removed), "old manual handler must be gone: {removed}");
    }
    assert!(APP_JS.contains("approval-dialog"));
    assert!(APP_JS.contains("recovery_required"));
    assert!(APP_JS.contains("document.hidden"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `& "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-ui test_ui_organizer_flow_and_live_progress_hooks --quiet`
Expected: FAIL on missing `function outcomeForItem(`.

- [ ] **Step 3: Implement organizer UI flow, outcomes, hydration, and polling in `app.js`**

1. **Loader/render plumbing:** add `state.organizer`; split pure `fetchPlanDetail(planId)` from `loadPlanDetail(planId)` so Home can fetch latest plan read-only; remove all handlers/references to deleted IDs (`btn-run-analysis`, plan action buttons, old apply handler) and keep `btn-confirm-approve`, `btn-cancel-approve`, nav, refresh, inventory, review queue, history inspect/verify/rollback, settings save/test AI/doctor.
2. **Home rendering:** `loadOverview()` (when not busy) calls `cmd_overview`; fills existing hidden stat IDs as before; sets `state.recoveryActive`; updates recovery banner as before but instead of touching `btn-execute-apply`, updates `btn-organize` / `btn-org-recovery`; if latest plan exists fetch its plan detail via `cmd_load_plan`; call `renderOrganizerHome(data, plan)` and `hydrateLastOutcome(data)` (only when `state.organizer.result` is null). `renderOrganizerHome` sets `#org-headline`/`#org-subcopy`:
   - no config: `Needs setup` + `Set up folders to organize your files.` + button text `Set Up Folders` (click routes to Settings).
   - recovery active: `Needs attention` + `Review the unfinished move before organizing again.`; hide `btn-organize`, show `btn-org-recovery` (`switchSection("history")`).
   - busy phases: `Scanning files…` / `Review and confirm` / `Moving files…`; CTA disabled.
   - latest plan `COMPLETED` with success result: `Done`; latest plan `READY` (no tx): `Plan ready`; otherwise `Ready to organize` + `Scans, checks what is safe, and shows you the plan first.`
   - stat tiles: plan MOVE/PROTECT/REVIEW/DUPLICATE counts; if no plan show `—`; `org-stat-move-label` is `Moved` when plan.status === `COMPLETED`, else `Will move`; kept `PROTECT` count; review/duplicate counts; `#org-kept-list` renders PROTECT/kept items with `outcomeForItem` markers (use createElement/textContent; show up to 6 and "… and N more in Organization Plan"); no move controls.
   - ensure `btn-organize.disabled = state.organizer.busy || state.recoveryActive`; when unconfigured not disabled (routes to Settings).
3. **Result rendering:** `renderOrganizerResult(kind, title, detail, actionSection)` displays `#org-result` (remove `.hidden`; set `is-success`/`is-error`/`is-warn`/`is-neutral`), sets title/detail, shows `#org-result-action` label depending action (e.g. `Open Execution History` or `Review kept files`) and stores section; store `state.organizer.result = { kind, title, detail, actionSection }`; button click switches section. Persistent until next Organize start; hydrate only when no session result.
4. **Read-only Plan/Inventory/History views:** `renderPlanOutcomes(plan)` groups items into Will move, Stayed untouched (project/dependency highlighted with `[KEPT]`), Needs your review, Duplicates — not moved inside `#plan-outcomes`; update `#plan-summary-bar` in plain language (status + counts + hash compact); keep technical `#plan-items-tbody` populated; remove button disable updates for removed controls. `loadInventory` displays human status labels via `humanStatus` with marker/kind mapping for `INDEPENDENT` (`[MOVE] Ready`), `PROJECT_MEMBER` (`[KEPT] Project file`), `DEPENDENCY_TARGET` (`[KEPT] Dependency`), `PROTECTED` (`[KEPT] Protected`), `LOCKED` (`[KEPT] Locked`), `REVIEW` (`[REVIEW] Needs review`), `DUPLICATE` (`[DUP] Duplicate`), fallback raw. `loadHistory` translates transaction state display via `humanTxState`; `inspectTx` uses `operationLabel`; keep raw state in `title` for audit.
5. **One-click flow:** wire `btn-organize` click → `organizeFiles()`. If busy return; if no config (`state.organizer` stores `hasConfig` from overview; or check config flag) switch Settings; if recovery active switch History. Otherwise:
   - clear `state.organizer.result`, set busy=true, phase=`preparing`, disable CTA, startPixelStage("scan"), setBusy("Scanning files..."); invoke `cmd_run_analysis` with `{ useAi: $("#chk-use-ai").checked, model: $("#set-ai-model").value || null }`.
   - get plan id from `res.plan.plan_id`, load plan via `cmd_load_plan`; stop scan stage complete; if MOVE count === 0: finish with neutral/success result `Nothing needs to move` / `Everything is safe or kept untouched.`; busy=false; refresh `loadOverview()`; return (no dialog/approve/apply).
   - if MOVE count > 0: set phase=`awaiting-confirm`, render plan in dialog (`openApprovalDialog(plan)` similar to old helper) filling required IDs + `approval-kept-count` = PROTECT count, risk summary; show dialog; keep busy=true while dialog open.
   - prepare errors: stop scan error, busy=false; render error `Could not start — no files moved` with actual error; refresh `loadOverview()`; try/catch no uncaught errors.
6. **Dialog cancel/confirm:** Cancel button, dialog `cancel` event (Escape), and `close` cleanup must when awaiting-confirm close dialog, set busy=false/phase=`idle`, render neutral `Canceled — no files moved.`; do not call approve/apply. Confirm button: guard busy/phase; close dialog; phase=`approving`, call `cmd_approve_plan({ planId })`; on failure busy=false, render error `Could not start — no files moved` + actual error, refresh overview, stop; on success phase=`moving`, setBusy("Moving files..."), start exec pixel stage, render moving rows from plan MOVE items (`Waiting`), capture baseline IDs via `cmd_history` (`Set` of `id` where `plan_id === plan.id`), then call `cmd_apply_plan({ planId, execute: true, allowHighRisk: false })` while `pollOrganizerProgress(plan, baselineIds)` runs.
7. **Live polling implementation:** `pollOrganizerProgress(plan, baselineIds)` loops with ~400ms timeout, single in-flight guard (`progressInFlight`); if `document.hidden` skip network and reschedule; first query `cmd_history` until a tx `id` with `tx.plan_id === plan.id` and not in baselineIds appears (store `state.organizer.txId`); once found query `cmd_tx_progress({ txId })` each tick; call `updateMovingRows(progress.operations)` matching operations by `src_path` (fallback order) to MOVE rows; update `#moving-summary` with `${verified}/${total} moved` and current status labels; never set `Moved` until snapshot/apply response confirms. Stop via `stopOrganizerPolling()` (clearTimeout, null flags) in `finally`. On final success apply response `{ tx_id, moved, state }`: stop poll, do one final `cmd_tx_progress` if `tx_id` exists and update rows (fallback mark all MOVE rows `Moved` only when returned `state === "COMMITTED"`), stop exec stage complete, busy=false, phase=`idle`, render success `Moved N files` (replace N with `res.moved`; if moved===0 use `Nothing needed to move`) with action History; refresh `loadOverview()`; `loadPlans()`/`loadHistory()` if those sections need update (safe to await). On apply/approve error: stop poll; discover latest new tx via one `cmd_history` (if still unknown), if found query `cmd_tx_progress` and update rows; render error/warn `Needs attention — check what happened` with actual error when tx exists, otherwise `Could not start — no files moved`; if discovering tx/progress fails, render `Result unknown — check Execution History before retrying.`; stop exec stage error; busy=false; phase=`idle`; refresh `loadOverview()` so real recovery banner/disabled state appears; never auto-retry.
8. **Navigation/recovery/busy guard:** `switchSection("overview")` and `btn-refresh-all` skip `loadOverview()` while `state.organizer.busy` (show current live state); other tabs still allow navigation. `loadOverview()` must not run while busy and must preserve session result (skip hydration if `state.organizer.result` exists). Hydration `hydrateLastOutcome(data)`: if idle and no session result and latest plan exists, get `cmd_history`; newest tx for latest plan → `cmd_tx_progress`; map `COMMITTED` → success `Last run: Moved ${verifiedCount} files` (or `Nothing needed to move` if zero), `ROLLED_BACK` → neutral `Last run: Restored`, recovery states (`ROLLBACK_REQUIRED`, `PARTIAL_ROLLBACK`, `ROLLING_BACK`, `ABORTED`, `OPEN`, `EXECUTING`, `VERIFIED`) → warn `Last run needs attention` detail state + action History; no tx + plan READY → neutral `Plan ready` detail `Click Organize Files to scan again and review what will move.`; no tx + plan COMPLETED → success `Last run: Nothing needed to move`; catch hydration errors silently/no result. Ensure status dot/busy label update via `setBusy`; at idle `Ready`.
9. **Reduced-motion/no-GSAP guard:** all new motion uses existing `motionOk()`; when absent/reduced, still show result/dialog/rows immediately with no inline opacity/visibility hiding; do not add untracked infinite animation loops. Keep existing pixel stage/ASCII functions/tests.

- [ ] **Step 4: Run Rust tests + syntax check**

Run: `& "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-ui --quiet; node --check crates/ifm-ui/ui/app.js; & "$env:USERPROFILE\.cargo\bin\cargo.exe" fmt --all -- --check; & "$env:USERPROFILE\.cargo\bin\cargo.exe" clippy -p ifm-ui --all-targets -- -D warnings`
Expected: all `ifm-ui` tests (now 15) pass, node syntax exit 0, fmt/clippy clean.

- [ ] **Step 5: Temp Playwright live smoke + screenshots (not committed)**

Create/run `%LOCALAPPDATA%\Temp\opencode\ui-check\organizer-smoke.mjs` using the existing temp Playwright-core/Chromium pattern, local HTTP server serving `crates/ifm-ui/ui` with the exact CSP header. Mock `window.__TAURI__.core.invoke`; collect console/page errors/CSP violations. Required scenarios:
- Mixed plan fixture (1 MOVE `smoke-plan-hash`, 1 `project_member` PROTECT, 1 `dependency_target` PROTECT, 1 REVIEW, 1 DUPLICATE): initial Home shows outcome tiles and kept rows with `[KEPT]`/`Part of a project — left untouched`/`Needed by a project — left untouched`, no move controls; click Organize → scan stage active → approval dialog shows phrase `This will move files. Review the plan.`, `smoke-plan-hash`, move count 1, `approval-kept-count` 2; Cancel → no `cmd_approve_plan`/`cmd_apply_plan` invoked, result `Canceled — no files moved.`
- Confirm path with deferred apply: approve called; apply called with `execute:true, allowHighRisk:false`; history returns new `tx_live`; staged `cmd_tx_progress` responses PENDING → IN_PROGRESS → APPLIED → VERIFIED update rows `Waiting` → `Moving…` → `Checking…` → `Moved`; success result only after apply resolves and says `Moved 1 files`; overview refresh occurs; verify navigation to another tab and back preserves live state while busy; verify no `cmd_overview` called while apply promise pending.
- Error path: apply rejects with new tx state `ROLLBACK_REQUIRED` and op `FAILED`; result says `Needs attention`, failing row `Failed`, overview refresh returns recovery_required so banner visible and Organize hidden/disabled with Review recovery; separate catch path with no new tx shows `Could not start — no files moved`; history error path shows `Result unknown...` no success.
- Zero-move plan: no dialog/approve/apply, result `Nothing needs to move`; unconfigured fixture: `Set Up Folders` routes to Settings and no `cmd_run_analysis`; initial recovery fixture: disabled/hidden Organize, Review recovery goes to History; reload hydration: fresh page with history COMMITTED + tx_progress VERIFIED shows `Last run: Moved ...`.
- Reduced-motion context and a context where vendor GSAP is fulfilled with a stub comment: no page errors, Home/dialog/result/rows visible without GSAP; narrow 960×640 recovery + long paths/hashes: no horizontal overflow, hash visible/wrapped.
- Save screenshots in temp `.../ui-check/screenshots/` (`organizer-home.png`, `organizer-preview-dialog.png`, `organizer-moving.png`, `organizer-result.png`, `organizer-recovery.png`, `organizer-narrow.png`) and inspect via read; fix CSS/JS issues found and rerun.
- Print `ORGANIZER_SMOKE_OK` and exit 0 on success.

- [ ] **Step 6: Commit (explicit paths only)**

```powershell
git add -- crates/ifm-ui/ui/app.js crates/ifm-ui/src/main.rs
git commit -m "feat(ui): add simplified one-click organizer flow" -- crates/ifm-ui/ui/app.js crates/ifm-ui/src/main.rs
```

---

### Task 4: Documentation update and full verification

**Files:**
- Modify: `docs/PHASE_R5_R6_REPORT.md`
- Test: full workspace gates + temp organizer smoke

**Interfaces:**
- Consumes all changes from Tasks 1–3; no new code interfaces.

- [ ] **Step 1: Update R5/R6 report**

In `docs/PHASE_R5_R6_REPORT.md` R5 UI section add one concise bullet documenting the simplified Organizer Home (single Organize action with mandatory confirmation dialog, plain per-file outcomes, `[KEPT]` dependency/project markers, read-only Plan tab, persistent result/hydration, read-only `cmd_tx_progress` live per-file progress, unchanged safety rules/7 sections/CSP).

- [ ] **Step 2: Run full gates**

Run:
```powershell
& "$env:USERPROFILE\.cargo\bin\cargo.exe" fmt --all -- --check
& "$env:USERPROFILE\.cargo\bin\cargo.exe" clippy --workspace --all-targets -- -D warnings
& "$env:USERPROFILE\.cargo\bin\cargo.exe" test --workspace --quiet
& "$env:USERPROFILE\.cargo\bin\cargo.exe" build -p ifm-ui --quiet
node --check crates/ifm-ui/ui/app.js
node "$env:LOCALAPPDATA\Temp\opencode\ui-check\organizer-smoke.mjs"
```
Expected: every command exit 0; workspace tests include new engine progress test + 15 `ifm-ui` tests; smoke prints `ORGANIZER_SMOKE_OK`. If a gate fails, fix the defect with a failing test first, rerun all gates, and include any fix in a path-scoped commit.

- [ ] **Step 3: Commit docs only**

```powershell
git add -- docs/PHASE_R5_R6_REPORT.md
git commit -m "docs: note simplified organizer UI flow" -- docs/PHASE_R5_R6_REPORT.md
```

---

## Final Verification Notes

- Do not modify or stage pre-existing dirty/untracked files; stage only the paths named by each task.
- Verify all existing Rust tests (7 sections, no mutation imports, approval phrase/hash, recovery banner, GSAP/CSP, reduced-motion, ASCII/pixel hooks, layout invariants, loader busy status) still pass alongside the new tests.
- Keep temp smoke script/screenshots outside the repo; final review will inspect the full branch diff and run whole-suite evidence.
