use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: PathBuf,
    pub line: usize,
    pub column: usize,
    pub rule: &'static str,
    pub message: String,
    pub help: String,
}

pub fn print_diagnostics(diagnostics: &[Diagnostic]) {
    for d in diagnostics {
        println!(
            "{}:{}:{} [{}] {}",
            d.file.display(),
            d.line,
            d.column,
            d.rule,
            d.message
        );
        if !d.help.is_empty() {
            println!("  help: {}", d.help);
        }
    }
}
