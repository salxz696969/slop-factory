//! What a shell inherits: this server's own variables without those that are about the server.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};

type Variables = Vec<(OsString, OsString)>;

/// Variables of the program that started the server. The terminal ones name another terminal.
const NOT_PASSED_ON: [&str; 10] = [
    "PORT",
    "ELECTRON_RENDERER_PORT",
    "ELECTRON_RUN_AS_NODE",
    "TMUX",
    "TMUX_PANE",
    "STY",
    "WINDOW",
    "ZELLIJ",
    "ZELLIJ_SESSION_NAME",
    "ZELLIJ_PANE_ID",
];

fn same(one: &OsStr, other: &str, windows: bool) -> bool {
    if windows {
        one.eq_ignore_ascii_case(other)
    } else {
        one == other
    }
}

fn find(variables: &Variables, name: &str, windows: bool) -> Option<usize> {
    variables
        .iter()
        .position(|(held, _)| same(held, name, windows))
}

pub fn get<'a>(variables: &'a Variables, name: &str) -> Option<&'a OsStr> {
    find(variables, name, cfg!(windows)).map(|at| variables[at].1.as_os_str())
}

fn passes(name: &OsStr) -> bool {
    let upper = name.to_string_lossy().to_uppercase();
    !upper.starts_with("T3CODE_")
        && !upper.starts_with("VITE_")
        && !NOT_PASSED_ON.contains(&upper.as_str())
}

pub fn build(own: &BTreeMap<String, String>, unset: &[String], thread: &str) -> Variables {
    build_from(std::env::vars_os(), own, unset, thread, cfg!(windows))
}

fn build_from(
    server: impl Iterator<Item = (OsString, OsString)>,
    own: &BTreeMap<String, String>,
    unset: &[String],
    thread: &str,
    windows: bool,
) -> Variables {
    let mut variables: Variables = server
        .filter(|(name, _)| passes(name) && !unset.iter().any(|other| same(name, other, windows)))
        .collect();
    let set =
        |variables: &mut Variables, name: &str, value: &str| match find(variables, name, windows) {
            Some(at) => variables[at].1 = value.into(),
            None => variables.push((name.into(), value.into())),
        };
    // The name that tools know this terminal by.
    set(&mut variables, "TERM_PROGRAM", "slop-factory");
    set(
        &mut variables,
        "TERM_PROGRAM_VERSION",
        env!("CARGO_PKG_VERSION"),
    );
    for (name, value) in own {
        set(&mut variables, name, value);
    }
    set(&mut variables, "T3CODE_THREAD_ID", thread);
    if !windows || find(&variables, "TERM", windows).is_none() {
        set(&mut variables, "TERM", "xterm-256color");
    }
    let color = find(&variables, "COLORTERM", windows).map(|at| variables[at].1.is_empty());
    if color.unwrap_or(true) && !own.contains_key("COLORTERM") {
        set(&mut variables, "COLORTERM", "truecolor");
    }
    // The fish shell asks what the terminal is and can wait 10 seconds for the answer.
    match find(&variables, "fish_features", windows) {
        Some(at) => {
            let features = variables[at].1.to_string_lossy().into_owned();
            if features.is_empty() {
                variables[at].1 = "no-query-term".into();
            } else if !features.contains("query-term") {
                variables[at].1 = format!("{features},no-query-term").into();
            }
        }
        None => variables.push(("fish_features".into(), "no-query-term".into())),
    }
    variables
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built(windows: bool, own: &[(&str, &str)], unset: &[&str]) -> BTreeMap<String, String> {
        let server = [
            ("Path", "C:\\bin"),
            ("PORT", "1"),
            ("T3CODE_DEV_AUTH_TOKEN", "secret"),
            ("t3code_other", "secret"),
            ("VITE_X", "1"),
            ("TERM", "dumb"),
            ("API_KEY", "host"),
            ("TERM_PROGRAM", "Other"),
        ];
        let server = server
            .into_iter()
            .map(|(name, value)| (name.into(), value.into()));
        let own = own
            .iter()
            .map(|(name, value)| ((*name).into(), (*value).into()))
            .collect();
        let unset: Vec<String> = unset.iter().map(|name| (*name).into()).collect();
        build_from(server, &own, &unset, "thread", windows)
            .into_iter()
            .map(|(name, value)| (name.into_string().unwrap(), value.into_string().unwrap()))
            .collect()
    }

    #[test]
    fn keeps_the_servers_own_variables_out() {
        let linux = built(false, &[("T3CODE_PROJECT_ROOT", "/p")], &["API_KEY"]);
        let names: Vec<_> = linux.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "COLORTERM",
                "Path",
                "T3CODE_PROJECT_ROOT",
                "T3CODE_THREAD_ID",
                "TERM",
                "TERM_PROGRAM",
                "TERM_PROGRAM_VERSION",
                "fish_features"
            ]
        );
        assert_eq!(linux["TERM"], "xterm-256color");
        assert_eq!(linux["TERM_PROGRAM"], "slop-factory");
    }

    #[test]
    fn windows_names_have_no_case() {
        let windows = built(true, &[("PATH", "D:\\bin")], &["api_key"]);
        assert_eq!(windows["Path"], "D:\\bin");
        assert!(!windows.contains_key("PATH") && !windows.contains_key("API_KEY"));
        assert_eq!(windows["TERM"], "dumb");
    }
}
