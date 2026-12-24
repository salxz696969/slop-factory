//! `!` in the message box: runs one command in the project and gives its output back.
//! The original is `shellCommand/http.ts`.

use super::permissions;
use super::process::{Limits, command, run};
use crate::App;
use crate::db::Failure;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use regex::Regex;
use serde::Deserialize;
use serde_json::json;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(10 * 60);
const HEAD_CHARS: usize = 10_000;
const TAIL_CHARS: usize = 20_000;

#[derive(Deserialize)]
struct Asked {
    cwd: String,
    command: String,
}

pub fn routes() -> Router<App> {
    Router::new().route("/api/shell-command", post(answer))
}

/// The variables of this server and its launcher that a command should not see.
pub fn hidden_variable(name: &str) -> bool {
    let name = name.to_uppercase();
    name.starts_with("T3CODE_")
        || name.starts_with("VITE_")
        || matches!(
            name.as_str(),
            "PORT"
                | "ELECTRON_RENDERER_PORT"
                | "ELECTRON_RUN_AS_NODE"
                | "TMUX"
                | "TMUX_PANE"
                | "STY"
                | "WINDOW"
                | "ZELLIJ"
                | "ZELLIJ_SESSION_NAME"
                | "ZELLIJ_PANE_ID"
        )
}

/// What Node's `stripVTControlCharacters` removes: colours, cursor moves and titles.
fn without_control_sequences(text: &str) -> String {
    static SEQUENCE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"[\x1B\u{9B}][\[\]()#;?]*",
            r"(?:(?:(?:(?:;[-a-zA-Z\d/\#&.:=?%@~_]+)*",
            r"|[a-zA-Z\d]+(?:;[-a-zA-Z\d/\#&.:=?%@~_]*)*)?",
            r"(?:\x07|\x1B\x5C|\u{9C}))",
            r"|(?:(?:\d{1,4}(?:;\d{0,4})*)?[\dA-PR-TZcf-nq-uy=><~]))",
        ))
        .expect("a valid pattern")
    });
    SEQUENCE.replace_all(text, "").into_owned()
}

/// Keeps the start and, because errors come last, more of the end. It counts as JavaScript does.
fn limited(output: &str) -> String {
    let units: Vec<u16> = output.encode_utf16().collect();
    if units.len() <= HEAD_CHARS + TAIL_CHARS {
        return output.to_owned();
    }
    let omitted = units.len() - HEAD_CHARS - TAIL_CHARS;
    let head = String::from_utf16_lossy(&units[..HEAD_CHARS]);
    let tail = String::from_utf16_lossy(&units[units.len() - TAIL_CHARS..]);
    format!("{head}\n[… {omitted} characters left out …]\n{tail}")
}

fn shell(asked: &Asked) -> tokio::process::Command {
    let cwd = Path::new(&asked.cwd);
    #[cfg(windows)]
    let mut shell = {
        let program = super::process::system32(r"WindowsPowerShell\v1.0\powershell.exe");
        let mut shell = command(program, cwd);
        // PowerShell's own exit code only says whether the last statement failed.
        let script = format!(
            "[Console]::OutputEncoding = $OutputEncoding = [System.Text.UTF8Encoding]::new()\n\
             $ProgressPreference = 'SilentlyContinue'\n{}\n\
             if (-not $?) {{ if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; exit 1 }}",
            asked.command
        );
        shell.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &script,
        ]);
        shell
    };
    #[cfg(not(windows))]
    let mut shell = {
        let program = std::env::var_os("SHELL").filter(|shell| !shell.is_empty());
        let mut shell = command(program.unwrap_or_else(|| "/bin/sh".into()), cwd);
        shell.args(["-c", &asked.command]);
        shell
    };
    for (name, _) in std::env::vars_os() {
        if hidden_variable(&name.to_string_lossy()) {
            shell.env_remove(name);
        }
    }
    shell.env("NO_COLOR", "1");
    shell
}

async fn result(asked: &Asked) -> Result<String, Failure> {
    let limits = Limits {
        time: TIME_LIMIT,
        bytes: MAX_OUTPUT_BYTES,
    };
    let Some(finished) = run(shell(asked), Some(b""), limits).await? else {
        return Ok(json!({ "output": "", "exitCode": null }).to_string());
    };
    let parts: Vec<String> = [finished.text(), finished.error_text()]
        .iter()
        .map(|text| {
            let text = without_control_sequences(text).replace("\r\n", "\n");
            text.trim_end().to_owned()
        })
        .filter(|text| !text.is_empty())
        .collect();
    let code = finished.code.ok_or("a signal ended the command")?;
    Ok(json!({ "output": limited(&parts.join("\n")), "exitCode": code }).to_string())
}

/// The command stops when the request is dropped, because this future is dropped with it.
async fn answer(State(app): State<App>, headers: HeaderMap, body: Bytes) -> Response {
    let session = match crate::sign_in(&app, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    if !session.allows("terminal:operate") {
        let refusal = permissions::refusal("terminal:operate");
        return crate::json_response(StatusCode::FORBIDDEN, refusal.to_string());
    }
    let Ok(asked) = serde_json::from_slice::<Asked>(&body) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match result(&asked).await {
        Ok(answer) => crate::json_response(StatusCode::OK, answer),
        Err(error) => {
            eprintln!("A command could not run: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_colours_and_titles() {
        let text = "\u{1b}[1;31mred\u{1b}[0m \u{1b}]0;title\u{7}plain \u{1b}[2K\u{1b}[?25lend";
        assert_eq!(without_control_sequences(text), "red plain end");
    }

    #[test]
    fn leaves_the_middle_of_a_long_output_out() {
        let long = "a".repeat(HEAD_CHARS) + "xyz" + &"b".repeat(TAIL_CHARS);
        let short = limited(&long);
        assert!(short.contains("a\n[… 3 characters left out …]\nb"));
        assert!(!short.contains('x'));
        assert_eq!(limited("short"), "short");
    }

    #[test]
    fn hides_the_variables_of_the_server() {
        assert!(hidden_variable("T3CODE_DEV_AUTH_TOKEN"));
        assert!(hidden_variable("vite_ws_url"));
        assert!(hidden_variable("Port"));
        assert!(!hidden_variable("PATH"));
    }
}
