use std::fs;
use std::path::Path;
use std::process::ExitCode;

use task_bound_writes::{ProposedWrite, TaskManifest, evaluate};

const HELP: &str = "\
task-bound: fail-closed preflight for a proposed MCP write

Usage:
  task-bound check --task <manifest.json> --write <proposal.json>

Both files are read-only inputs. The program never calls MCP or performs a write.

Exit codes:
  0  exact task binding allows the proposal
  2  task binding denies the proposal
  64 invalid arguments or input
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args == ["--help"] || args == ["help"] {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }

    match parse_check_args(&args) {
        Ok((task_path, write_path)) => run_check(&task_path, &write_path),
        Err(message) => {
            eprintln!("{message}\n\n{HELP}");
            ExitCode::from(64)
        }
    }
}

fn parse_check_args(args: &[String]) -> Result<(String, String), &'static str> {
    if args.first().map(String::as_str) != Some("check") {
        return Err("expected the 'check' command");
    }
    if args.len() != 5 {
        return Err("check requires --task and --write exactly once");
    }

    let mut task = None;
    let mut write = None;
    let mut index = 1;
    while index < args.len() {
        let value = args.get(index + 1).ok_or("missing option value")?;
        match args[index].as_str() {
            "--task" if task.is_none() => task = Some(value.clone()),
            "--write" if write.is_none() => write = Some(value.clone()),
            _ => return Err("unknown or duplicate option"),
        }
        index += 2;
    }

    Ok((
        task.ok_or("missing --task")?,
        write.ok_or("missing --write")?,
    ))
}

fn run_check(task_path: &str, write_path: &str) -> ExitCode {
    let manifest: TaskManifest = match read_json(Path::new(task_path)) {
        Ok(value) => value,
        Err(error) => return input_error("task manifest", &error),
    };
    let proposal: ProposedWrite = match read_json(Path::new(write_path)) {
        Ok(value) => value,
        Err(error) => return input_error("write proposal", &error),
    };

    let result = evaluate(&manifest, &proposal);
    match serde_json::to_string(&result) {
        Ok(output) => println!("{output}"),
        Err(error) => {
            eprintln!("could not serialize decision: {error}");
            return ExitCode::from(64);
        }
    }

    if result.allows_write() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", path.display()))
}

fn input_error(kind: &str, error: &str) -> ExitCode {
    eprintln!("invalid {kind}: {error}");
    ExitCode::from(64)
}

#[cfg(test)]
mod tests {
    use super::parse_check_args;

    #[test]
    fn parses_check_arguments_in_any_order() {
        let args = ["check", "--write", "proposal.json", "--task", "task.json"].map(str::to_owned);
        assert_eq!(
            parse_check_args(&args),
            Ok(("task.json".to_owned(), "proposal.json".to_owned()))
        );
    }

    #[test]
    fn rejects_duplicate_options() {
        let args = ["check", "--task", "one.json", "--task", "two.json"].map(str::to_owned);
        assert!(parse_check_args(&args).is_err());
    }
}
