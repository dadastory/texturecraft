//! Integration tests, built as one test binary: each file is a module. They call `run` in-process,
//! except where a test needs the real binary (a protocol on stdio, the environment).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod cli;
mod man_and_completions;
mod process;
mod protocol;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Nextest supplies the runtime path when a test archive runs on another machine.
fn cli_binary() -> OsString {
    std::env::var_os("CARGO_BIN_EXE_texturecraft-cli")
        .or_else(|| std::env::var_os("NEXTEST_BIN_EXE_texturecraft-cli"))
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_texturecraft-cli").into())
}

/// The binary under test. Built for the tests, it links the renderer with `test-support` (a
/// dev-dependency), so it never opens the user's GPU pipeline cache.
fn cli_command() -> std::process::Command {
    std::process::Command::new(cli_binary())
}

/// What `run` returned and wrote.
pub struct Outcome {
    pub code: i32,
    pub out: String,
    pub err: String,
}

pub fn invoke<I, T>(args: I) -> Outcome
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    // The tests must not depend on the desktop settings of the machine running them; no arguments stays no arguments
    let mut args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    if !args.is_empty() {
        args.insert(0, OsString::from("--no-prefs"));
    }
    let (mut out, mut err) = (Vec::new(), Vec::new());

    // As on a computer without the AI-MCP flag, whatever flags this one has: `mcp` never looks for the open window
    let code = texturecraft_cli::run_without_window(args, &mut out, &mut err);
    Outcome { code, out: String::from_utf8_lossy(&out).into_owned(), err: String::from_utf8_lossy(&err).into_owned() }
}

/// A new, empty folder for one test.
pub fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("texturecraft-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A small project made by `new`.
pub fn project(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    let made = invoke(argv(&[&"new", &"builtin:cube", &path, &"--resolution", &"128"]));
    assert_eq!(made.code, 0, "{}", made.err);
    path
}

/// An argument vector from parts of different types (strings, paths).
pub fn argv(parts: &[&dyn AsRef<OsStr>]) -> Vec<OsString> {
    parts.iter().map(|p| p.as_ref().to_os_string()).collect()
}
