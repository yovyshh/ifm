#![forbid(unsafe_code)]
//! Thin headless command-line interface for ifm.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use ifm_engine::doctor::{Report, collect_report};
use ifm_engine::util::AppError;
use serde_json::Value;

const GIB: f64 = 1_073_741_824.0;

#[derive(Parser)]
#[command(
    name = "ifm",
    about = "Dependency-aware, non-destructive file organizer."
)]
struct Cli {
    /// Override the SQLite catalog path
    #[arg(long, global = true)]
    db: Option<PathBuf>,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Report environment diagnostics (read-only)
    Doctor {
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Initialize scan roots and destination root in the catalog
    Init {
        /// Scan root (repeatable)
        #[arg(long)]
        root: Vec<String>,
        /// Destination root for organized files
        #[arg(long)]
        target: String,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Scan roots into the inventory (read-only on source files)
    Scan {
        /// Override configured scan roots (repeatable)
        #[arg(long)]
        root: Vec<String>,
        /// Resume/reset an existing scan id
        #[arg(long)]
        resume: bool,
        /// Explicit scan id
        #[arg(long)]
        scan_id: Option<String>,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Detect projects and installed bundles
    Detect {
        /// Scan id (defaults to latest)
        #[arg(long)]
        scan_id: Option<String>,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Analyze dependencies with static adapters
    Analyze {
        /// Scan id (defaults to latest)
        #[arg(long)]
        scan_id: Option<String>,
        /// Restrict to one project id or root path
        #[arg(long)]
        project: Option<String>,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Classify files with Tier 1 rules, Tier 2 fallback, and optional Tier 3 local AI
    Classify {
        /// Scan id (defaults to latest)
        #[arg(long)]
        scan_id: Option<String>,
        /// Enable optional localhost-only Tier 3 Ollama AI for Tier 2 review items
        #[arg(long)]
        ai: bool,
        /// Optional Ollama model name (defaults to qwen3.5:9b)
        #[arg(long)]
        model: Option<String>,
        /// Limit number of files classified
        #[arg(long)]
        limit: Option<usize>,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Build a deterministic organization plan
    Plan {
        /// Scan id (defaults to latest)
        #[arg(long)]
        scan_id: Option<String>,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Preview a plan without mutating anything
    Preview {
        /// Plan id
        #[arg(long)]
        plan: String,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Approve a READY plan (binds plan_hash)
    Approve {
        /// Plan id
        #[arg(long)]
        plan: String,
        /// Confirm approval
        #[arg(long)]
        yes: bool,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Apply an APPROVED plan (preview unless --execute --yes)
    Apply {
        /// Plan id
        #[arg(long)]
        plan: String,
        /// Actually perform journaled moves
        #[arg(long)]
        execute: bool,
        /// Confirm execution
        #[arg(long)]
        yes: bool,
        /// Allow HIGH risk items
        #[arg(long)]
        allow_high_risk: bool,
        /// Force preview mode
        #[arg(long)]
        dry_run: bool,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Roll back a transaction (preview unless --execute --yes)
    Rollback {
        /// Transaction id
        #[arg(long)]
        tx: String,
        /// Actually reverse journaled moves
        #[arg(long)]
        execute: bool,
        /// Confirm execution
        #[arg(long)]
        yes: bool,
        /// Force preview mode
        #[arg(long)]
        dry_run: bool,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Verify/reconcile a transaction journal against disk
    Verify {
        /// Transaction id
        #[arg(long)]
        tx: String,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Show catalog/plan/transaction status
    Status {
        /// Transaction id
        #[arg(long)]
        tx: Option<String>,
        /// Plan id
        #[arg(long)]
        plan: Option<String>,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Show recent transactions
    History {
        /// Maximum rows
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Inspect or resolve the Needs Manual Review queue
    Review {
        #[command(subcommand)]
        action: ReviewAction,
    },
    /// Inspect or test localhost Ollama models (read-only)
    Models {
        #[command(subcommand)]
        action: ModelsAction,
    },
}

#[derive(Subcommand)]
enum ModelsAction {
    /// List models reported by localhost Ollama
    List {
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Run a synthetic classification smoke test against a localhost Ollama model
    Test {
        /// Model name (defaults to qwen3.5:9b)
        #[arg(long)]
        model: Option<String>,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ReviewAction {
    /// List queued review items
    List {
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Resolve one review item with a concrete category
    Resolve {
        /// File id from the inventory
        #[arg(long)]
        file_id: i64,
        /// Category to assign
        #[arg(long)]
        category: String,
        /// Optional subcategory
        #[arg(long)]
        subcategory: Option<String>,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
}

fn render_human(report: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "ifm doctor");
    let _ = writeln!(
        out,
        "  platform : {} {} ({}) {}",
        report.platform.system,
        report.platform.release,
        report.platform.version,
        report.platform.machine
    );
    let _ = writeln!(out, "  ifm      : {}", report.ifm.version);
    let _ = writeln!(out, "  sqlite   : {}", report.sqlite.version);
    let _ = writeln!(
        out,
        "  database : {} (reported only; not created)",
        report.paths.db_path
    );
    let _ = writeln!(out, "  cwd      : {}", report.paths.cwd);
    for drive in &report.drives {
        let free = drive.free_bytes as f64 / GIB;
        let total = drive.total_bytes as f64 / GIB;
        let _ = writeln!(
            out,
            "  disk     : {} {:.1} GiB free of {:.1} GiB",
            drive.root, free, total
        );
    }
    if report.ollama.reachable {
        let _ = writeln!(
            out,
            "  ollama   : reachable at {} ({} models)",
            report.ollama.url,
            report.ollama.models.len()
        );
    } else {
        let _ = writeln!(
            out,
            "  ollama   : not reachable at {} ({})",
            report.ollama.url,
            report
                .ollama
                .error
                .as_deref()
                .unwrap_or("no response details")
        );
    }
    match &report.gpu {
        Some(gpu) => {
            let _ = writeln!(
                out,
                "  gpu      : {}, {}, driver {}",
                gpu.name, gpu.memory_total, gpu.driver_version
            );
        }
        None => {
            let _ = writeln!(out, "  gpu      : nvidia-smi unavailable or no NVIDIA GPU");
        }
    }
    out
}

fn print_value(value: &Value, json: bool) -> Result<(), AppError> {
    let _ = json;
    let text =
        serde_json::to_string_pretty(value).map_err(|e| AppError::internal(e.to_string()))?;
    println!("{text}");
    Ok(())
}

fn run(cli: Cli) -> Result<(), AppError> {
    let command = match cli.command {
        Commands::Doctor { json } => {
            let report = collect_report();
            if json {
                let text = serde_json::to_string_pretty(&report)
                    .map_err(|e| AppError::internal(e.to_string()))?;
                println!("{text}");
            } else {
                print!("{}", render_human(&report));
            }
            return Ok(());
        }
        Commands::Models { action } => match action {
            ModelsAction::List { json } => {
                let v = ifm_engine::classify::models_list();
                return print_value(&v, json);
            }
            ModelsAction::Test { model, json } => {
                let v = ifm_engine::classify::models_test(model.as_deref())?;
                return print_value(&v, json);
            }
        },
        other => other,
    };
    let db_path = cli.db.unwrap_or_else(ifm_engine::default_db_path);
    let conn = ifm_engine::open_database(&db_path)?;
    match command {
        Commands::Init { root, target, json } => {
            let v = ifm_engine::config::init(&conn, root, target)?;
            print_value(&v, json)
        }
        Commands::Scan {
            root,
            resume,
            scan_id,
            json,
        } => {
            let roots = if root.is_empty() { None } else { Some(root) };
            let v = ifm_engine::scan::scan(&conn, roots, scan_id, resume)?;
            print_value(&v, json)
        }
        Commands::Detect { scan_id, json } => {
            let v = ifm_engine::detect::detect(&conn, scan_id.as_deref())?;
            print_value(&v, json)
        }
        Commands::Analyze {
            scan_id,
            project,
            json,
        } => {
            let v = ifm_engine::analyze::analyze(&conn, scan_id.as_deref(), project.as_deref())?;
            print_value(&v, json)
        }
        Commands::Classify {
            scan_id,
            ai,
            model,
            limit,
            json,
        } => {
            let v = ifm_engine::classify::classify_with_options(
                &conn,
                ifm_engine::classify::ClassifyOptions {
                    scan_id,
                    ai,
                    model,
                    ollama_base_url: None,
                    limit,
                },
            )?;
            print_value(&v, json)
        }
        Commands::Plan { scan_id, json } => {
            let v = ifm_engine::plan::create_plan(&conn, scan_id.as_deref())?;
            print_value(&v, json)
        }
        Commands::Preview { plan, json } => {
            let v = ifm_engine::plan::load_plan(&conn, &plan)?;
            print_value(&v, json)
        }
        Commands::Approve { plan, yes, json } => {
            let v = ifm_engine::plan::approve_plan(&conn, &plan, yes)?;
            print_value(&v, json)
        }
        Commands::Apply {
            plan,
            execute,
            yes,
            allow_high_risk,
            dry_run,
            json,
        } => {
            let v =
                ifm_engine::execute::apply(&conn, &plan, execute, yes, allow_high_risk, dry_run)?;
            print_value(&v, json)
        }
        Commands::Rollback {
            tx,
            execute,
            yes,
            dry_run,
            json,
        } => {
            let v = ifm_engine::recover::rollback(&conn, &tx, execute, yes, dry_run)?;
            print_value(&v, json)
        }
        Commands::Verify { tx, json } => {
            let v = ifm_engine::recover::verify_tx(&conn, &tx)?;
            print_value(&v, json)
        }
        Commands::Status { tx, plan, json } => {
            let v = ifm_engine::query::status(&conn, tx.as_deref(), plan.as_deref())?;
            print_value(&v, json)
        }
        Commands::History { limit, json } => {
            let v = ifm_engine::query::history(&conn, limit)?;
            print_value(&v, json)
        }
        Commands::Doctor { .. } | Commands::Models { .. } => Ok(()),
        Commands::Review { action } => match action {
            ReviewAction::List { json } => {
                let v = ifm_engine::query::review_list(&conn)?;
                print_value(&v, json)
            }
            ReviewAction::Resolve {
                file_id,
                category,
                subcategory,
                json,
            } => {
                let v = ifm_engine::query::review_resolve(
                    &conn,
                    file_id,
                    &category,
                    subcategory.as_deref(),
                )?;
                print_value(&v, json)
            }
        },
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("ifm: {}", err.message);
            ExitCode::from(err.code)
        }
    }
}
