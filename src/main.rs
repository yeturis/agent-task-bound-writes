use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use task_bound_writes::{
    LexicalSemanticClassifier, ProposedWrite, TaskManifest, evaluate, evaluate_semantic,
};

const HELP: &str = "\
task-bound: fail-closed preflight for a proposed MCP write

Usage:
  task-bound check --task <manifest.json> --write <proposal.json> [--semantic lexical]

Both files are read-only inputs. The program never calls MCP or performs a write.
Semantic matching is disabled by default. The optional lexical classifier is
offline and runs only when explicitly requested.

Exit codes:
  0  task binding allows the proposal
  2  task binding denies the proposal
  64 invalid arguments or input
";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.is_empty() || args == [OsStr::new("--help")] || args == [OsStr::new("help")] {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }

    match parse_semantic_args(&args) {
        Ok((task_path, write_path, semantic)) => run_check(&task_path, &write_path, semantic),
        Err(message) => {
            eprintln!("{message}\n\n{HELP}");
            ExitCode::from(64)
        }
    }
}

fn parse_semantic_args(args: &[OsString]) -> Result<(PathBuf, PathBuf, bool), &'static str> {
    if args.len() == 7 {
        let semantic_index = args
            .iter()
            .position(|argument| argument == OsStr::new("--semantic"))
            .ok_or("unknown option")?;
        if semantic_index != 5
            || args.get(6).map(OsString::as_os_str) != Some(OsStr::new("lexical"))
        {
            return Err("--semantic must be followed by 'lexical'");
        }
        let (task, write) = parse_check_args(&args[..5])?;
        return Ok((task, write, true));
    }

    let (task, write) = parse_check_args(args)?;
    Ok((task, write, false))
}

fn parse_check_args(args: &[OsString]) -> Result<(PathBuf, PathBuf), &'static str> {
    if args.first().map(OsString::as_os_str) != Some(OsStr::new("check")) {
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
        match args[index].as_os_str() {
            option if option == OsStr::new("--task") && task.is_none() => {
                task = Some(PathBuf::from(value));
            }
            option if option == OsStr::new("--write") && write.is_none() => {
                write = Some(PathBuf::from(value));
            }
            _ => return Err("unknown or duplicate option"),
        }
        index += 2;
    }

    Ok((
        task.ok_or("missing --task")?,
        write.ok_or("missing --write")?,
    ))
}

fn run_check(task_path: &Path, write_path: &Path, semantic: bool) -> ExitCode {
    let manifest: TaskManifest = match read_json(task_path) {
        Ok(value) => value,
        Err(error) => return input_error("task manifest", &error),
    };
    let proposal: ProposedWrite = match read_json(write_path) {
        Ok(value) => value,
        Err(error) => return input_error("write proposal", &error),
    };

    let (serialized, allows_write) = if semantic {
        let result = evaluate_semantic(&manifest, &proposal, &LexicalSemanticClassifier);
        (serde_json::to_string(&result), result.allows_write())
    } else {
        let result = evaluate(&manifest, &proposal);
        (serde_json::to_string(&result), result.allows_write())
    };
    match serialized {
        Ok(output) => println!("{output}"),
        Err(error) => {
            eprintln!("could not serialize decision: {error}");
            return ExitCode::from(64);
        }
    }

    if allows_write {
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
    use super::{parse_check_args, parse_semantic_args};

    #[test]
    fn parses_check_arguments_in_any_order() {
        let args = ["check", "--write", "proposal.json", "--task", "task.json"].map(Into::into);
        assert_eq!(
            parse_check_args(&args),
            Ok(("task.json".into(), "proposal.json".into()))
        );
    }

    #[test]
    fn rejects_duplicate_options() {
        let args = ["check", "--task", "one.json", "--task", "two.json"].map(Into::into);
        assert!(parse_check_args(&args).is_err());
    }

    #[test]
    fn parses_explicit_lexical_semantic_mode() {
        let args = [
            "check",
            "--task",
            "task.json",
            "--write",
            "proposal.json",
            "--semantic",
            "lexical",
        ]
        .map(Into::into);

        assert_eq!(
            parse_semantic_args(&args),
            Ok(("task.json".into(), "proposal.json".into(), true))
        );
    }

    #[test]
    fn rejects_unknown_semantic_classifiers() {
        let args = [
            "check",
            "--task",
            "task.json",
            "--write",
            "proposal.json",
            "--semantic",
            "model",
        ]
        .map(Into::into);

        assert!(parse_semantic_args(&args).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn preserves_non_utf8_file_names() {
        use std::os::unix::ffi::OsStringExt;

        let task = OsString::from_vec(b"task-\xff.json".to_vec());
        let write = OsString::from_vec(b"write-\xfe.json".to_vec());
        let args = vec![
            "check".into(),
            "--task".into(),
            task.clone(),
            "--write".into(),
            write.clone(),
        ];

        assert_eq!(
            parse_check_args(&args),
            Ok((PathBuf::from(task), PathBuf::from(write)))
        );
    }
}
