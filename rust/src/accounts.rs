//! The agents' accounts from the settings: which program to run, with which home and environment.

use crate::App;
use crate::process;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub id: String,
    pub driver: &'static str,
    pub name: String,
    pub enabled: bool,
    pub binary: String,
    /// The agent's own home folder when it is not the usual one.
    pub home: Option<PathBuf>,
    pub arguments: Vec<String>,
    pub custom_models: Vec<Value>,
    environment: Vec<(String, Option<String>)>,
}

pub const CLAUDE: &str = "claudeAgent";
pub const CODEX: &str = "codex";

/// What a Claude that started this server leaves in the environment. With it, the Claude started
/// here would act as part of that one. The list is that of `ClaudeHome.ts`.
const OF_ANOTHER_CLAUDE: [&str; 13] = [
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_HOST_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_DESKTOP_APP_VERSION",
    "CLAUDE_EFFORT",
    "CLAUDE_PID",
    "CLAUDE_AGENT_SDK_VERSION",
    "ELECTRON_RUN_AS_NODE",
];

/// Splits launch arguments as a shell does: spaces part them, quotes keep them together.
fn split(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (mut word, mut quote) = (None::<String>, None);
    for letter in text.chars() {
        match (quote, letter) {
            (Some(open), _) if letter == open => quote = None,
            (None, '"' | '\'') => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            (None, ' ' | '\t' | '\n') => out.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    out.extend(word);
    out
}

fn read(id: &str, driver: &'static str, value: &Value) -> Account {
    let config = &value["config"];
    let words = |name: &str| {
        config[name]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let environment = value["environment"].as_array().into_iter().flatten();
    Account {
        id: id.to_owned(),
        driver,
        name: value["displayName"]
            .as_str()
            .unwrap_or(if driver == CLAUDE { "Claude" } else { "Codex" })
            .to_owned(),
        enabled: value["enabled"]
            .as_bool()
            .or(config["enabled"].as_bool())
            .unwrap_or(true),
        binary: words("binaryPath")
            .unwrap_or(if driver == CLAUDE { "claude" } else { "codex" })
            .to_owned(),
        home: words("homePath").map(process::expand),
        arguments: split(words("launchArgs").unwrap_or_default()),
        custom_models: config["customModels"]
            .as_array()
            .cloned()
            .unwrap_or_default(),
        environment: environment
            .filter_map(|entry| {
                let name = entry["name"].as_str()?.to_owned();
                Some((name, entry["value"].as_str().map(str::to_owned)))
            })
            .collect(),
    }
}

/// All Claude and Codex accounts, the standard ones first. Other agents are not here yet.
pub fn all(settings: &Value) -> Vec<Account> {
    let instances = &settings["providerInstances"];
    let mut out = vec![
        read(CODEX, CODEX, &instances[CODEX]),
        read(CLAUDE, CLAUDE, &instances[CLAUDE]),
    ];
    for (id, value) in instances.as_object().into_iter().flatten() {
        let driver = match value["driver"].as_str() {
            Some(CLAUDE) => CLAUDE,
            Some(CODEX) => CODEX,
            _ => continue,
        };
        if id != CLAUDE && id != CODEX {
            out.push(read(id, driver, value));
        }
    }
    out
}

pub fn find(app: &App, id: &str) -> Option<Account> {
    all(&app.settings.get())
        .into_iter()
        .find(|account| account.id == id)
}

impl Account {
    /// The environment of its program: this server's own, without what does not belong there.
    pub fn environment(&self) -> HashMap<String, String> {
        let mut out: HashMap<String, String> = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .collect();
        let set = |out: &mut HashMap<String, String>, name: &str, value: Option<String>| {
            if cfg!(windows) {
                out.retain(|known, _| !known.eq_ignore_ascii_case(name));
            } else {
                out.remove(name);
            }
            if let Some(value) = value {
                out.insert(name.to_owned(), value);
            }
        };
        if self.driver == CLAUDE {
            for name in OF_ANOTHER_CLAUDE {
                set(&mut out, name, None);
            }
            set(&mut out, "CLAUDE_CODE_ENTRYPOINT", Some("t3-code".into()));
        }
        for (name, value) in &self.environment {
            // A secret that is kept elsewhere has no value here, and an inherited one of the same
            // name must not stand in for it.
            set(&mut out, name, value.clone());
        }
        if let Some(home) = &self.home {
            let name = if self.driver == CLAUDE {
                "CLAUDE_CONFIG_DIR"
            } else {
                "CODEX_HOME"
            };
            set(&mut out, name, Some(process::plain(home)));
        }
        out
    }

    pub fn program(&self, environment: &HashMap<String, String>) -> Option<PathBuf> {
        let path = environment
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("PATH"))
            .map(|(_, value)| value.as_str());
        process::find(&self.binary, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_accounts_and_their_environment() {
        let accounts = all(&json!({ "providerInstances": {
            "codex": { "driver": "codex", "enabled": false },
            "work": { "driver": "claudeAgent", "displayName": "Work",
                "config": { "homePath": "/w", "launchArgs": "--a 'b c' \"\"" },
                "environment": [{ "name": "KEY", "value": "v" }, { "name": "PATH" }] },
            "other": { "driver": "cursor" },
        }}));
        let ids: Vec<_> = accounts.iter().map(|account| account.id.as_str()).collect();
        assert_eq!(ids, ["codex", "claudeAgent", "work"]);
        assert!(!accounts[0].enabled && accounts[1].enabled);
        assert_eq!(accounts[2].arguments, ["--a", "b c", ""]);
        let environment = accounts[2].environment();
        assert_eq!(environment["KEY"], "v");
        assert_eq!(environment["CLAUDE_CONFIG_DIR"], "/w");
        assert!(!environment.contains_key("PATH"));
        assert!(!environment.contains_key("CLAUDECODE"));
    }
}
