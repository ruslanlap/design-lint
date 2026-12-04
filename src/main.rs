mod checker;
mod config;
mod report;

use clap::Parser;
use config::Config;
use ignore::WalkBuilder;
use rayon::prelude::*;
use report::Format;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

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

    let mut diagnostics: Vec<_> = files
        .par_iter()
        .flat_map(|path| match fs::read_to_string(path) {
            Ok(source) => checker::check_file(path, &source, &config),
            Err(_) => Vec::new(),
        })
        .collect();

    diagnostics.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then(a.line.cmp(&b.line))
            .then(a.column.cmp(&b.column))
    });

    // Machine-readable formats must be the only thing on stdout.
    let machine = cli.format != Format::Text;
    print!("{}", report::render(cli.format, &diagnostics));

    if diagnostics.is_empty() {
        let msg = format!(
            "design-lint: 0 issues found across {} file(s).",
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
            "\ndesign-lint: {} issue(s) found across {} file(s).",
            diagnostics.len(),
            files.len()
        );
        ExitCode::FAILURE
    }
}
