mod checker;
mod config;
mod fix;
mod report;
mod suppress;

use clap::Parser;
use config::Config;
use ignore::WalkBuilder;
use rayon::prelude::*;
use report::Format;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Parser, Debug)]
#[command(
    name = "design-lint",
    version,
    about = "Fast Rust linter for design system rules"
)]
struct Cli {
    /// Files or directories to lint
    #[arg(default_value = ".")]
    paths: Vec<PathBuf>,

    /// Path to design-lint.toml configuration file
    #[arg(short, long, default_value = "design-lint.toml")]
    config: PathBuf,

    /// Output format
    #[arg(short, long, value_enum, default_value_t = Format::Text)]
    format: Format,

    /// Apply automatic fixes in place (raw colors listed in `raw_colors.tokens`)
    #[arg(long)]
    fix: bool,
}

/// Lints one file. With `fix`, applies fixes, rewrites the file and returns
/// the diagnostics that remain together with the number of fixes applied.
fn lint_file(path: &Path, config: &Config, fix: bool) -> (Vec<report::Diagnostic>, usize) {
    let Ok(source) = fs::read_to_string(path) else {
        return (Vec::new(), 0);
    };
    let diagnostics = checker::check_file(path, &source, config);
    if !fix || diagnostics.iter().all(|d| d.fix.is_none()) {
        return (diagnostics, 0);
    }
    let (fixed, applied) = fix::apply(&source, &diagnostics);
    if applied == 0 {
        return (diagnostics, 0);
    }
    if let Err(err) = fs::write(path, &fixed) {
        eprintln!("design-lint: could not write {}: {err}", path.display());
        return (diagnostics, 0);
    }
    (checker::check_file(path, &fixed, config), applied)
}

fn is_supported_file(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("tsx" | "jsx" | "ts" | "js" | "css" | "scss")
    )
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    let config = if cli.config.exists() {
        match Config::load(&cli.config) {
            Ok(cfg) => cfg,
            Err(err) => {
                eprintln!("Error: {}", err);
                return ExitCode::from(2);
            }
        }
    } else {
        Config::default()
    };

    let mut files = Vec::new();
    for root in &cli.paths {
        if root.is_file() {
            if is_supported_file(root) {
                files.push(root.clone());
            }
            continue;
        }
        for entry in WalkBuilder::new(root).build().flatten() {
            let path = entry.path();
            if path.is_file() && is_supported_file(path) {
                files.push(path.to_path_buf());
            }
        }
    }

    let fixed_total = AtomicUsize::new(0);
    let mut diagnostics: Vec<_> = files
        .par_iter()
        .flat_map(|path| {
            let (diags, fixed) = lint_file(path, &config, cli.fix);
            fixed_total.fetch_add(fixed, Ordering::Relaxed);
            diags
        })
        .collect();
    let fixed_total = fixed_total.into_inner();

    diagnostics.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then(a.line.cmp(&b.line))
            .then(a.column.cmp(&b.column))
    });

    // Machine-readable formats must be the only thing on stdout.
    let machine = cli.format != Format::Text;
    print!("{}", report::render(cli.format, &diagnostics));

    let fixed_note = if fixed_total > 0 {
        format!(" Fixed {fixed_total} issue(s).")
    } else {
        String::new()
    };

    if diagnostics.is_empty() {
        let msg = format!(
            "design-lint: 0 issues found across {} file(s).{fixed_note}",
            files.len()
        );
        if machine {
            eprintln!("{msg}");
        } else {
            println!("{msg}");
        }
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "\ndesign-lint: {} issue(s) found across {} file(s).{fixed_note}",
            diagnostics.len(),
            files.len()
        );
        ExitCode::FAILURE
    }
}
