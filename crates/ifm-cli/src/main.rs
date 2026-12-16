#![forbid(unsafe_code)]
//! Thin headless command-line interface for ifm.

use std::fmt::Write as _;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use ifm_engine::doctor::{Report, collect_report};

const GIB: f64 = 1_073_741_824.0;

#[derive(Parser)]
#[command(
    name = "ifm",
    about = "Dependency-aware, non-destructive file organizer."
)]
struct Cli {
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

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Commands::Doctor { json } => {
            let report = collect_report();
            if json {
                match serde_json::to_string_pretty(&report) {
                    Ok(text) => {
                        println!("{text}");
                        ExitCode::SUCCESS
                    }
                    Err(err) => {
                        eprintln!("ifm: internal error: {err}");
                        ExitCode::from(10)
                    }
                }
            } else {
                print!("{}", render_human(&report));
                ExitCode::SUCCESS
            }
        }
    }
}
