#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Review-and-approve seven-section Tauri v2 desktop shell for `ifm`.
//!
//! This crate never imports `ifm-platform` or filesystem mutation primitives; all
//! read/write work is delegated to `ifm-engine` off the UI thread.

use std::path::PathBuf;

use serde_json::Value;
use tauri::State;

/// Shared read-only configuration holding the SQLite catalog path.
struct AppState {
    db_path: PathBuf,
}

async fn run_engine<F>(db_path: PathBuf, work: F) -> Result<Value, String>
where
    F: FnOnce(&ifm_engine::Connection) -> Result<Value, ifm_engine::AppError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let conn = ifm_engine::open_database(&db_path).map_err(|e| e.message)?;
        work(&conn).map_err(|e| e.message)
    })
    .await
    .map_err(|e| format!("background task failed: {e}"))?
}

#[tauri::command]
async fn cmd_overview(state: State<'_, AppState>) -> Result<Value, String> {
    run_engine(state.db_path.clone(), ifm_engine::query::overview).await
}

#[tauri::command]
async fn cmd_inventory_page(
    state: State<'_, AppState>,
    offset: usize,
    limit: usize,
    status_filter: Option<String>,
    search: Option<String>,
) -> Result<Value, String> {
    run_engine(state.db_path.clone(), move |conn| {
        ifm_engine::query::inventory_page(
            conn,
            None,
            offset,
            limit,
            status_filter.as_deref(),
            search.as_deref(),
        )
    })
    .await
}

#[tauri::command]
async fn cmd_projects_list(state: State<'_, AppState>) -> Result<Value, String> {
    run_engine(state.db_path.clone(), |conn| {
        ifm_engine::query::projects_list(conn, None)
    })
    .await
}

#[tauri::command]
async fn cmd_dependency_graph(
    state: State<'_, AppState>,
    max_nodes: Option<usize>,
) -> Result<Value, String> {
    let cap = max_nodes.unwrap_or(2000);
    run_engine(state.db_path.clone(), move |conn| {
        ifm_engine::query::dependency_graph(conn, None, cap)
    })
    .await
}

#[tauri::command]
async fn cmd_plans_list(state: State<'_, AppState>) -> Result<Value, String> {
    run_engine(state.db_path.clone(), |conn| {
        ifm_engine::query::plans_list(conn, 50)
    })
    .await
}

#[tauri::command]
async fn cmd_load_plan(state: State<'_, AppState>, plan_id: String) -> Result<Value, String> {
    run_engine(state.db_path.clone(), move |conn| {
        ifm_engine::plan::load_plan(conn, &plan_id)
    })
    .await
}

#[tauri::command]
async fn cmd_review_list(state: State<'_, AppState>) -> Result<Value, String> {
    run_engine(state.db_path.clone(), ifm_engine::query::review_list).await
}

#[tauri::command]
async fn cmd_review_resolve(
    state: State<'_, AppState>,
    file_id: i64,
    category: String,
    subcategory: Option<String>,
) -> Result<Value, String> {
    run_engine(state.db_path.clone(), move |conn| {
        ifm_engine::query::review_resolve(conn, file_id, &category, subcategory.as_deref())
    })
    .await
}

#[tauri::command]
async fn cmd_history(state: State<'_, AppState>) -> Result<Value, String> {
    run_engine(state.db_path.clone(), |conn| {
        ifm_engine::query::history(conn, 50)
    })
    .await
}

#[tauri::command]
async fn cmd_tx_status(state: State<'_, AppState>, tx_id: String) -> Result<Value, String> {
    run_engine(state.db_path.clone(), move |conn| {
        ifm_engine::query::status(conn, Some(&tx_id), None)
    })
    .await
}

#[tauri::command]
async fn cmd_tx_progress(state: State<'_, AppState>, tx_id: String) -> Result<Value, String> {
    run_engine(state.db_path.clone(), move |conn| {
        ifm_engine::progress::tx_progress(conn, &tx_id)
    })
    .await
}

#[tauri::command]
async fn cmd_init_config(
    state: State<'_, AppState>,
    roots: Vec<String>,
    target: String,
) -> Result<Value, String> {
    run_engine(state.db_path.clone(), move |conn| {
        ifm_engine::config::init(conn, roots, target)
    })
    .await
}

#[tauri::command]
async fn cmd_clear_config(state: State<'_, AppState>) -> Result<Value, String> {
    run_engine(state.db_path.clone(), ifm_engine::config::clear).await
}

#[tauri::command]
async fn cmd_run_analysis(
    state: State<'_, AppState>,
    use_ai: bool,
    model: Option<String>,
) -> Result<Value, String> {
    run_engine(state.db_path.clone(), move |conn| {
        let scan = ifm_engine::scan::scan(conn, None, None, false)?;
        let detect = ifm_engine::detect::detect(conn, None)?;
        let analyze = ifm_engine::analyze::analyze(conn, None, None)?;
        let classify = ifm_engine::classify::classify_with_options(
            conn,
            ifm_engine::classify::ClassifyOptions {
                scan_id: None,
                ai: use_ai,
                model,
                ollama_base_url: None,
                limit: None,
            },
        )?;
        let plan = ifm_engine::plan::create_plan(conn, None)?;
        Ok(serde_json::json!({
            "scan": scan,
            "detect": detect,
            "analyze": analyze,
            "classify": classify,
            "plan": plan
        }))
    })
    .await
}

#[tauri::command]
async fn cmd_rebuild_plan(state: State<'_, AppState>) -> Result<Value, String> {
    run_engine(state.db_path.clone(), |conn| {
        ifm_engine::plan::create_plan(conn, None)
    })
    .await
}

#[tauri::command]
async fn cmd_approve_plan(state: State<'_, AppState>, plan_id: String) -> Result<Value, String> {
    run_engine(state.db_path.clone(), move |conn| {
        ifm_engine::plan::approve_plan(conn, &plan_id, true)
    })
    .await
}

#[tauri::command]
async fn cmd_apply_plan(
    state: State<'_, AppState>,
    plan_id: String,
    execute: bool,
    allow_high_risk: bool,
) -> Result<Value, String> {
    run_engine(state.db_path.clone(), move |conn| {
        ifm_engine::execute::apply(conn, &plan_id, execute, execute, allow_high_risk, !execute)
    })
    .await
}

#[tauri::command]
async fn cmd_verify_tx(state: State<'_, AppState>, tx_id: String) -> Result<Value, String> {
    run_engine(state.db_path.clone(), move |conn| {
        ifm_engine::recover::verify_tx(conn, &tx_id)
    })
    .await
}

#[tauri::command]
async fn cmd_rollback_tx(
    state: State<'_, AppState>,
    tx_id: String,
    execute: bool,
) -> Result<Value, String> {
    run_engine(state.db_path.clone(), move |conn| {
        ifm_engine::recover::rollback(conn, &tx_id, execute, execute, !execute)
    })
    .await
}

#[tauri::command]
async fn cmd_doctor() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let report = ifm_engine::doctor::collect_report();
        serde_json::to_value(report).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("doctor task failed: {e}"))?
}

#[tauri::command]
async fn cmd_models_list() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(ifm_engine::classify::models_list)
        .await
        .map_err(|e| format!("models task failed: {e}"))
}

#[tauri::command]
async fn cmd_models_test(model: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        ifm_engine::classify::models_test(model.as_deref()).map_err(|e| e.message)
    })
    .await
    .map_err(|e| format!("models test task failed: {e}"))?
}

#[tauri::command]
async fn cmd_pick_folder(title: Option<String>) -> Result<Option<String>, String> {
    let mut dialog = rfd::AsyncFileDialog::new();
    if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
        dialog = dialog.set_title(t);
    }
    Ok(dialog
        .pick_folder()
        .await
        .map(|handle| handle.path().to_string_lossy().into_owned()))
}

#[tauri::command]
async fn cmd_safe_user_folders() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(ifm_engine::config::safe_user_folders)
        .await
        .map_err(|e| format!("safe user folders task failed: {e}"))
}

#[tauri::command]
fn cmd_win_minimize(window: tauri::Window) -> Result<(), String> {
    window.minimize().map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_win_toggle_maximize(window: tauri::Window) -> Result<bool, String> {
    let maximized = window.is_maximized().map_err(|e| e.to_string())?;
    if maximized {
        window.unmaximize().map_err(|e| e.to_string())?;
        Ok(false)
    } else {
        window.maximize().map_err(|e| e.to_string())?;
        Ok(true)
    }
}

#[tauri::command]
fn cmd_win_close(window: tauri::Window) -> Result<(), String> {
    window.close().map_err(|e| e.to_string())
}

#[tauri::command]
fn cmd_win_start_drag(window: tauri::Window) -> Result<(), String> {
    window.start_dragging().map_err(|e| e.to_string())
}

fn main() {
    let db_path = ifm_engine::default_db_path();
    tauri::Builder::default()
        .manage(AppState { db_path })
        .invoke_handler(tauri::generate_handler![
            cmd_overview,
            cmd_inventory_page,
            cmd_projects_list,
            cmd_dependency_graph,
            cmd_plans_list,
            cmd_load_plan,
            cmd_review_list,
            cmd_review_resolve,
            cmd_history,
            cmd_tx_status,
            cmd_tx_progress,
            cmd_init_config,
            cmd_clear_config,
            cmd_run_analysis,
            cmd_rebuild_plan,
            cmd_approve_plan,
            cmd_apply_plan,
            cmd_verify_tx,
            cmd_rollback_tx,
            cmd_doctor,
            cmd_models_list,
            cmd_models_test,
            cmd_pick_folder,
            cmd_safe_user_folders,
            cmd_win_minimize,
            cmd_win_toggle_maximize,
            cmd_win_close,
            cmd_win_start_drag,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ifm-ui application");
}

#[cfg(test)]
mod tests {
    const INDEX_HTML: &str = include_str!("../ui/index.html");
    const APP_JS: &str = include_str!("../ui/app.js");
    const CARGO_TOML: &str = include_str!("../Cargo.toml");
    const MAIN_RS: &str = include_str!("main.rs");
    const TAURI_CONF: &str = include_str!("../tauri.conf.json");
    const GSAP_JS: &str = include_str!("../ui/vendor/gsap.min.js");
    const STYLES_CSS: &str = include_str!("../ui/styles.css");

    #[test]
    fn test_seven_sections() {
        let expected = [
            "Overview",
            "File Inventory",
            "Project Detection",
            "Dependency Graph",
            "Organization Plan",
            "Execution History",
            "Settings",
        ];
        let nav_count = INDEX_HTML.matches("class=\"nav-btn").count();
        assert_eq!(nav_count, 7, "UI must have exactly 7 navigation sections");
        let panel_count = INDEX_HTML.matches("class=\"section-panel").count();
        assert_eq!(panel_count, 7, "UI must have exactly 7 section panels");
        for title in expected {
            assert!(
                INDEX_HTML.contains(title),
                "Missing canonical section: {title}"
            );
        }
    }

    #[test]
    fn test_ui_no_mutation_import() {
        let prod_code = MAIN_RS.split("#[cfg(test)]").next().unwrap_or(MAIN_RS);
        assert!(
            !CARGO_TOML.contains("ifm-platform"),
            "ifm-ui must never depend on ifm-platform"
        );
        assert!(
            !CARGO_TOML.contains("ifm-store"),
            "ifm-ui must never depend directly on ifm-store"
        );
        assert!(
            !prod_code.contains("std::fs::"),
            "ifm-ui must never call std::fs directly"
        );
        assert!(
            !prod_code.contains("ifm_platform"),
            "ifm-ui must never import ifm_platform"
        );
    }

    #[test]
    fn test_approval_dialog_contains_required_warning_and_hash() {
        assert!(
            INDEX_HTML.contains("This will move files. Review the plan."),
            "Approval dialog must include the mandatory warning phrase"
        );
        assert!(
            INDEX_HTML.contains("approval-plan-hash"),
            "Approval dialog must render the plan hash"
        );
        assert!(
            APP_JS.contains("approval-dialog"),
            "App JS must gate approval behind the confirmation dialog"
        );
    }

    #[test]
    fn test_recovery_banner_present() {
        assert!(INDEX_HTML.contains("id=\"recovery-banner\""));
        assert!(APP_JS.contains("recovery_required"));
    }

    #[test]
    fn test_ui_uses_local_vendored_gsap_only() {
        assert!(
            INDEX_HTML.contains("<script src=\"vendor/gsap.min.js\"></script>"),
            "index.html must load vendored GSAP locally"
        );
        assert!(
            !INDEX_HTML.contains("src=\"http") && !INDEX_HTML.contains("href=\"http"),
            "UI must not reference external scripts or styles"
        );
        assert!(
            GSAP_JS.len() > 10_000 && GSAP_JS.contains("gsap"),
            "vendored GSAP bundle must be the real core bundle"
        );
        assert!(
            TAURI_CONF.contains("script-src 'self'") && !TAURI_CONF.contains("unsafe-eval"),
            "CSP must keep scripts self-hosted without unsafe-eval"
        );
    }

    #[test]
    fn test_ui_polish_hooks_present() {
        assert!(INDEX_HTML.contains("id=\"nav-indicator\""));
        assert!(INDEX_HTML.contains("id=\"status-dot\""));
        assert_eq!(INDEX_HTML.matches("class=\"nav-icon\"").count(), 7);
        assert!(INDEX_HTML.contains("<meta name=\"color-scheme\" content=\"dark light\""));
        assert!(STYLES_CSS.contains("--bg: #161616"));
        assert!(STYLES_CSS.contains("html[data-theme=\"light\"]"));
        assert!(STYLES_CSS.contains("prefers-reduced-motion"));
    }

    #[test]
    fn test_ui_ascii_theme_hooks_present() {
        assert!(
            INDEX_HTML.contains("<pre id=\"ascii-art\" class=\"ascii-art\" aria-hidden=\"true\">")
        );
        assert_eq!(INDEX_HTML.matches("class=\"nav-icon\"").count(), 7);
        assert!(!INDEX_HTML.contains("<svg class=\"nav-icon\""));
        assert!(STYLES_CSS.contains("--bg: #161616"));
        assert!(STYLES_CSS.contains("--accent: #c8f56a"));
        assert!(STYLES_CSS.contains(".card::before"));
        assert!(STYLES_CSS.contains("ascii-ink-3"));
        assert!(STYLES_CSS.contains("prefers-reduced-motion: reduce"));
    }

    #[test]
    fn test_ui_ascii_motion_and_art_hooks() {
        assert!(APP_JS.contains("function enhanceAsciiArt()"));
        assert!(APP_JS.contains("function animateAsciiArt()"));
        assert!(APP_JS.contains("function startAsciiLoop()"));
        assert!(APP_JS.contains("20000"));
        assert!(APP_JS.contains("ascii-ink-"));
        assert!(APP_JS.contains("function motionOk()"));
        assert!(APP_JS.contains("prefers-reduced-motion"));
        assert!(APP_JS.contains("clipPath"));
        assert!(APP_JS.contains("#c8f56a"));
        assert!(APP_JS.contains("animateAsciiArt();"));
        assert!(APP_JS.contains("startAsciiLoop();"));
    }

    #[test]
    fn test_ui_pixelized_scan_and_execution_hooks() {
        for id in [
            "scan-stage",
            "scan-grid",
            "scan-stage-label",
            "scan-progress",
            "exec-stage",
            "exec-grid",
            "exec-stage-label",
            "exec-progress",
        ] {
            assert!(INDEX_HTML.contains(&format!("id=\"{id}\"")), "missing {id}");
        }
        assert!(INDEX_HTML.contains("data-pixel-kind=\"scan\""));
        assert!(INDEX_HTML.contains("data-pixel-kind=\"exec\""));
        assert!(INDEX_HTML.contains("class=\"pixel-grid\""));
        assert!(INDEX_HTML.contains("class=\"pixel-beam\""));
        assert!(STYLES_CSS.contains(".pixel-stage"));
        assert!(STYLES_CSS.contains(".pixel-cell"));
        assert!(STYLES_CSS.contains(".pixel-tick"));
        assert!(STYLES_CSS.contains(".pixel-beam"));
        assert!(APP_JS.contains("function initPixelStages()"));
        assert!(APP_JS.contains("function startPixelStage("));
        assert!(APP_JS.contains("function stopPixelStage("));
        assert!(APP_JS.contains("pixel-cell"));
        assert!(APP_JS.contains("pixel-tick"));
    }

    #[test]
    fn test_ui_motion_guards_and_reduced_motion() {
        assert!(APP_JS.contains("window.gsap"));
        assert!(APP_JS.contains("prefers-reduced-motion"));
        assert!(APP_JS.contains("nav-indicator"));
        assert!(APP_JS.contains("empty-cell"));
        assert!(STYLES_CSS.contains("prefers-reduced-motion"));
    }

    #[test]
    fn test_recovery_layout_keeps_shell_inside_viewport() {
        let rule = |selector: &str| -> &str {
            let marker = format!("{selector} {{");
            let start = STYLES_CSS
                .find(&marker)
                .unwrap_or_else(|| panic!("missing CSS rule: {selector}"));
            let body_start = start + marker.len();
            let body_end = STYLES_CSS[body_start..]
                .find('}')
                .unwrap_or_else(|| panic!("unterminated CSS rule: {selector}"))
                + body_start;
            &STYLES_CSS[body_start..body_end]
        };
        let body = rule("body");
        assert!(body.contains("display: flex"));
        assert!(body.contains("flex-direction: column"));
        assert!(body.contains("overflow: hidden"));
        let shell = rule(".app-shell");
        assert!(shell.contains("flex: 1"));
        assert!(shell.contains("min-height: 0"));
        assert!(rule(".content").contains("overflow-y: auto"));
    }

    #[test]
    fn test_ui_loaders_clear_busy_status_on_error() {
        assert!(APP_JS.contains("async function runLoader(label, work)"));
        for label in [
            "Loading overview...",
            "Loading inventory...",
            "Loading projects...",
            "Loading graph...",
            "Loading plans...",
            "Loading history...",
            "Loading settings...",
        ] {
            assert!(
                APP_JS.contains(&format!("runLoader(\"{label}\"")),
                "loader missing shared status wrapper: {label}"
            );
        }
        assert!(APP_JS.contains("setBusy(\"Error\")"));
        assert!(APP_JS.contains("setBusy(\"Ready\")"));
    }

    #[test]
    fn test_ui_tx_progress_command_is_registered() {
        let prod = MAIN_RS.split("#[cfg(test)]").next().unwrap_or(MAIN_RS);
        assert!(prod.contains("async fn cmd_tx_progress"));
        assert!(prod.contains("ifm_engine::progress::tx_progress(conn, &tx_id)"));
        assert!(prod.contains("cmd_tx_progress,"));
        assert!(prod.contains("async fn cmd_pick_folder"));
        assert!(prod.contains("cmd_pick_folder,"));
        assert!(prod.contains("async fn cmd_safe_user_folders"));
        assert!(prod.contains("cmd_safe_user_folders,"));
    }

    #[test]
    fn test_ui_organizer_home_markup_and_styles() {
        let org_ids = [
            "btn-organize",
            "org-headline",
            "org-subcopy",
            "org-result",
            "org-result-title",
            "org-result-detail",
            "org-result-action",
            "org-stat-move",
            "org-stat-keep",
            "org-stat-review",
            "org-stat-duplicate",
            "org-stat-move-label",
            "org-kept-list",
            "org-activity",
            "moving-panel",
            "moving-summary",
            "moving-tbody",
            "btn-org-recovery",
            "plan-outcomes",
            "approval-kept-count",
        ];
        for id in org_ids {
            assert!(
                INDEX_HTML.contains(&format!("id=\"{id}\"")),
                "missing organizer id {id}"
            );
        }
        assert!(INDEX_HTML.contains(
            "<button type=\"button\" id=\"btn-organize\" class=\"btn btn-primary btn-organize\">organize</button>"
        ));
        for tui_id in [
            "btn-file-router",
            "file-router-drawer",
            "btn-scope-folder",
            "btn-scope-window",
            "btn-top-settings",
            "live-move-stage",
            "live-src-list",
            "live-pipe-lanes",
            "live-dst-buckets",
            "set-theme-mode",
            "set-accent-mode",
            "chk-ui-motion",
        ] {
            assert!(
                INDEX_HTML.contains(&format!("id=\"{tui_id}\"")),
                "missing TUI id {tui_id}"
            );
        }
        for removed in [
            "btn-run-analysis",
            "btn-open-approve",
            "btn-preview-apply",
            "btn-execute-apply",
            "btn-rebuild-plan",
        ] {
            assert!(
                !INDEX_HTML.contains(removed),
                "old manual control must be removed: {removed}"
            );
        }
        let overview = INDEX_HTML
            .split("<!-- 1. Overview -->")
            .nth(1)
            .unwrap()
            .split("<!-- 2. File Inventory -->")
            .next()
            .unwrap();
        assert!(overview.contains("id=\"scan-stage\""));
        assert!(overview.contains("id=\"exec-stage\""));
        assert!(!overview.contains("chk-use-ai"));
        let settings = INDEX_HTML.split("<!-- 7. Settings -->").nth(1).unwrap();
        assert!(settings.contains("id=\"chk-use-ai\""));
        assert!(settings.contains("id=\"overview-env\""));
        assert!(INDEX_HTML.contains("id=\"approval-kept-count\""));
        assert!(INDEX_HTML.contains("Nothing is deleted or overwritten."));
        for class_or_rule in [
            ".organizer-hero",
            ".btn-organize",
            ".org-stat",
            ".org-result",
            ".org-result.is-error",
            ".moving-panel",
            ".move-status",
            ".plan-group",
            ".plan-outcome",
            ".outcome-marker",
            "prefers-reduced-motion",
        ] {
            assert!(
                STYLES_CSS.contains(class_or_rule),
                "missing organizer style hook {class_or_rule}"
            );
        }
    }

    #[test]
    fn test_ui_organizer_flow_and_live_progress_hooks() {
        for needle in [
            "function outcomeForItem(",
            "function humanStatus(",
            "function humanTxState(",
            "function renderOrganizerHome(",
            "function renderPlanOutcomes(",
            "function renderMovingRows(",
            "function updateMovingRows(",
            "function renderOrganizerResult(",
            "function hydrateLastOutcome(",
            "function organizeFiles(",
            "function pollOrganizerProgress(",
            "function stopOrganizerPolling(",
            "function operationLabel(",
            "cmd_tx_progress",
            "allowHighRisk: false",
            "Part of a project — left untouched",
            "Needed by a project — left untouched",
            "[KEPT]",
            "Needs your review — not moved",
            "Duplicate — report only, not moved",
            "Not started — no files moved",
            "Result unknown — check Execution History before retrying.",
        ] {
            assert!(
                APP_JS.contains(needle),
                "missing organizer JS hook: {needle}"
            );
        }
        for removed in [
            "btn-run-analysis",
            "btn-open-approve",
            "btn-rebuild-plan",
            "btn-preview-apply",
            "btn-execute-apply",
        ] {
            assert!(
                !APP_JS.contains(removed),
                "old manual handler must be gone: {removed}"
            );
        }
        assert!(APP_JS.contains("approval-dialog"));
        assert!(APP_JS.contains("recovery_required"));
        assert!(APP_JS.contains("document.hidden"));
    }

    #[test]
    fn test_ui_organizer_busy_status_survives_loaders() {
        for needle in [
            "function organizerBusyLabel()",
            "function setIdleBusy()",
            "return \"Scanning files...\";",
            "return \"Review and confirm...\";",
            "return \"Approving plan...\";",
            "return \"Moving files...\";",
            "setBusy(organizerBusyLabel() || label);",
        ] {
            assert!(
                APP_JS.contains(needle),
                "missing organizer busy status guard: {needle}"
            );
        }
        assert!(
            APP_JS.matches("setIdleBusy();").count() >= 2,
            "runLoader and test-AI finalizers must restore organizer busy status"
        );
    }
}
