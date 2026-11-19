//! `note-lab-cli`: read and change one Note Lab notebook from the shell
//! (shell slice). See `note_lab::cli` and `--help`.
use std::io::Write;

fn main() {
    let args = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect::<Result<Vec<String>, _>>();
    let out = match args {
        Ok(args) => note_lab::cli::run(args),
        Err(_) => note_lab::cli::Output {
            code: 2,
            stdout: String::new(),
            stderr: "Arguments must be valid UTF-8 text.\n".into(),
        },
    };
    let _ = std::io::stdout().write_all(out.stdout.as_bytes());
    let _ = std::io::stderr().write_all(out.stderr.as_bytes());
    std::process::exit(out.code);
}
