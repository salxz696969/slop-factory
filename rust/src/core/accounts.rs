//! The agents' accounts from the settings: which program to run, with which home and environment.

use super::program;
use crate::App;
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokio::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub id: String,
    pub driver: &'static str,
    pub name: String,
    pub enabled: bool,
    /// Projects that have a choice of their own.
    enabled_in: Vec<(String, bool)>,
    pub binary: String,
    /// The agent's own home folder when it is not the usual one.
    pub home: Option<PathBuf>,
    /// Only Codex: a folder for the sign-in of this account, see `codex_home.rs`.
    pub own_folder: Option<PathBuf>,
    pub arguments: Vec<String>,
    pub custom_models: Vec<Value>,
    environment: Vec<(String, Option<String>)>,
}

/// For a thread whose account was removed.
pub const GONE: &str = "This account is not in the settings any more. Choose another one.";

pub const CLAUDE: &str = "claudeAgent";
pub const CODEX: &str = "codex";
const ARGUMENTS: &str = "T3CODE_CODEX_LAUNCH_ARGS";

/// What a Claude that started this server leaves in the environment. With it, the Claude started
/// here would act as part of that one. The list is that of `ClaudeHome.ts`.
const OF_ANOTHER_CLAUDE: [&str; 14] = [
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
    "CLAUDE_CODE_EFFORT_LEVEL",
    "CLAUDE_PID",
    "CLAUDE_AGENT_SDK_VERSION",
    "ELECTRON_RUN_AS_NODE",
];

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
        enabled: value["enabled"] != false && config["enabled"] != false,
        enabled_in: Vec::new(),
        binary: words("binaryPath")
            .unwrap_or(if driver == CLAUDE { "claude" } else { "codex" })
            .to_owned(),
        home: words("homePath").map(expand),
        own_folder: words("shadowHomePath")
            .filter(|_| driver == CODEX)
            .map(expand),
        arguments: words("launchArgs")
            .and_then(|words| shell_words::split(words).ok())
            .unwrap_or_default(),
        custom_models: config["customModels"]
            .as_array()
            .cloned()
            .unwrap_or_default(),
        environment: environment
            .filter_map(|entry| {
                let name = entry["name"].as_str()?.to_owned();
                // A secret value is kept elsewhere; `known` puts it here.
                let elsewhere = entry["valueRedacted"] == true || !entry["secret"].is_null();
                let value = entry["value"].as_str().filter(|_| !elsewhere);
                Some((name, value.map(str::to_owned)))
            })
            .collect(),
    }
}

/// The kind of agent behind an account. Other agents are not here yet.
pub fn driver_of(accounts: &[Account], id: &str) -> Option<&'static str> {
    accounts
        .iter()
        .find(|account| account.id == id)
        .map(|account| account.driver)
}

/// Whether a project may use an account. One that is not known fails later, with its own words.
pub fn is_on(accounts: &[Account], project: &str, id: &str) -> bool {
    let account = accounts.iter().find(|account| account.id == id);
    account.is_none_or(|account| {
        let own = account.enabled_in.iter().find(|(of, _)| of == project);
        own.map_or(account.enabled, |(_, on)| *on)
    })
}

pub fn off(project: &str, id: &str) -> String {
    format!("Provider instance \"{id}\" is disabled for project {project}.")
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
    let projects = settings["projectSettingsOverrides"].as_object();
    for (project, own) in projects.into_iter().flatten() {
        for account in &mut out {
            if let Some(on) = own["providerInstances"][&account.id]["enabled"].as_bool() {
                account.enabled_in.push((project.clone(), on));
            }
        }
    }
    out
}

/// All accounts, ready to start their programs.
pub fn known(app: &App) -> Vec<Account> {
    let settings = app.settings.get();
    let mut accounts = all(&settings);
    let everywhere = std::env::var(ARGUMENTS).ok();
    for account in &mut accounts {
        for (name, value) in &mut account.environment {
            if value.is_none() {
                *value = crate::preferences::secret_of(&app.identity.data_dir, &account.id, name);
            }
        }
        account.take_arguments(everywhere.as_deref());
        let config = &settings["providerInstances"][&account.id]["config"];
        // As `CodexManagedHome.ts`, so that such an account never uses the sign-in of another one.
        if account.driver == CODEX
            && account.id != CODEX
            && account.own_folder.is_none()
            && config["setupMode"] == "managed"
        {
            let folder = app.identity.data_dir.join("providers").join(CODEX);
            account.own_folder = Some(folder.join(&account.id).join("shadow"));
        }
        account.name_plugins();
    }
    accounts
}

pub fn find(app: &App, id: &str) -> Option<Account> {
    known(app).into_iter().find(|account| account.id == id)
}

/// `~` is the home folder of the person.
fn expand(path: &str) -> PathBuf {
    let rest = path
        .strip_prefix('~')
        .map(|rest| rest.trim_start_matches(['/', '\\']));
    match (rest, std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

fn absolute(folder: &Path) -> PathBuf {
    std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned())
}

impl Account {
    /// As `resolveCodexLaunchArgs`: a variable of the account, or of this server, takes the place
    /// of the arguments in the settings.
    fn take_arguments(&mut self, everywhere: Option<&str>) {
        if self.driver != CODEX {
            return;
        }
        let own = self.environment.iter().rfind(|(name, _)| name == ARGUMENTS);
        let words = own.map_or(everywhere, |(_, value)| value.as_deref());
        if let Some(words) = words.filter(|words| !words.trim().is_empty()) {
            self.arguments = shell_words::split(words).unwrap_or_default();
        }
    }

    /// Codex takes its own plugins only from its folder, and the shared settings name the shared one.
    fn name_plugins(&mut self) {
        let Some(own) = &self.own_folder else { return };
        let plugins = absolute(own).join(".tmp/bundled-marketplaces/openai-bundled");
        let plugins = plugins.components().collect::<PathBuf>();
        let plugins = serde_json::json!(plugins.to_string_lossy());
        let setting = format!("marketplaces.openai-bundled.source={plugins}");
        // First, so that the person's own arguments win.
        self.arguments.splice(0..0, ["-c".to_owned(), setting]);
    }

    /// Where its program is, or what to tell the person.
    pub fn program(&self) -> Result<PathBuf, String> {
        let what = if self.driver == CLAUDE {
            "Claude Code"
        } else {
            "Codex"
        };
        program::find(&self.binary).ok_or_else(|| {
            format!(
                "{what} was not found ({}). Install it, or set its path in Settings.",
                self.binary
            )
        })
    }

    /// The `--settings` among the arguments of a Claude account. This server gives settings of its
    /// own as well, and Claude takes only one of them.
    pub fn claude_settings(&self, cwd: &Path) -> Result<Value, String> {
        let mut found = None;
        for (index, word) in self.arguments.iter().enumerate() {
            if word == "--settings" {
                found = Some(self.arguments.get(index + 1).map_or("", String::as_str));
            } else if let Some(value) = word.strip_prefix("--settings=") {
                found = Some(value);
            }
        }
        let Some(value) = found.map(str::trim) else {
            return Ok(Value::Object(Default::default()));
        };
        // The text can hold a sign-in, so no message repeats it.
        let read = if value.starts_with('{') {
            serde_json::from_str(value).ok()
        } else {
            std::fs::read_to_string(cwd.join(expand(value)))
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
        };
        read.filter(Value::is_object).ok_or_else(|| {
            "The --settings in the launch arguments of this Claude account cannot be read."
                .to_owned()
        })
    }

    /// The arguments of a Claude account without its `--settings`.
    pub fn claude_arguments(&self) -> Vec<String> {
        let mut kept = Vec::new();
        let mut words = self.arguments.iter();
        while let Some(word) = words.next() {
            if word == "--settings" {
                words.next();
            } else if !word.starts_with("--settings=") {
                kept.push(word.clone());
            }
        }
        kept
    }

    /// The arguments of a Codex account that also fit a single question, or the list of servers.
    /// As `codexExecLaunchArgs` and `codexMcpListLaunchArgs`: they say where the text goes.
    pub fn codex_arguments(&self, only_list: bool) -> Vec<String> {
        const VALUES: [&str; 6] = ["--config", "-c", "--enable", "--disable", "--profile", "-p"];
        let off = |feature: &str| {
            matches!(feature, "apps" | "connectors" | "plugins")
                || (!only_list && matches!(feature, "hooks" | "codex_hooks"))
        };
        let mut kept = Vec::new();
        let mut words = self.arguments.iter().peekable();
        while let Some(word) = words.next() {
            let word = match word.as_bytes() {
                [b'-', b'c' | b'p', next, ..] if *next != b'=' => {
                    format!("{}={}", &word[..2], &word[2..])
                }
                _ => word.clone(),
            };
            let name = word.split_once('=').map_or(word.as_str(), |(name, _)| name);
            let takes_value = VALUES.contains(&name) || (!only_list && name == "--local-provider");
            if !only_list && matches!(word.as_str(), "--strict-config" | "--oss") {
                kept.push(word);
            } else if takes_value && word.len() > name.len() {
                if !(name == "--enable" && off(&word[name.len() + 1..])) {
                    kept.push(word);
                }
            } else if takes_value
                && let Some(value) = words.next_if(|value| !value.starts_with('-'))
                && !(name == "--enable" && off(value))
            {
                kept.extend([word, value.clone()]);
            }
        }
        kept
    }

    /// What a variable is for this account's program.
    pub fn variable(&self, name: &str) -> Option<String> {
        let same = |own: &str| own == name || (cfg!(windows) && own.eq_ignore_ascii_case(name));
        match self.environment.iter().rfind(|(own, _)| same(own)) {
            Some((_, value)) => value.clone(),
            None => std::env::var(name).ok(),
        }
    }

    /// The agent's own folder, when the settings or a variable name one.
    pub fn set_home(&self) -> Option<PathBuf> {
        let name = if self.driver == CLAUDE {
            "CLAUDE_CONFIG_DIR"
        } else {
            "CODEX_HOME"
        };
        let from_variable = || {
            let value = self.variable(name)?;
            let value = value.trim();
            (!value.is_empty()).then(|| expand(value))
        };
        self.home.clone().or_else(from_variable)
    }

    /// The folder with the sign-in of this account. Two accounts can share one.
    pub fn sign_in_folder(&self) -> PathBuf {
        match &self.own_folder {
            Some(own) => absolute(own),
            None => self.home_folder(),
        }
    }

    /// The agent's own folder, also when it is the usual one. All accounts with this folder have
    /// the same threads, whatever sign-in they use.
    pub fn home_folder(&self) -> PathBuf {
        let usual = if self.driver == CLAUDE {
            ".claude"
        } else {
            ".codex"
        };
        let usual = || std::env::home_dir().unwrap_or_default().join(usual);
        absolute(&self.set_home().unwrap_or_else(usual))
    }

    /// Gives the program the environment of this account: this server's own, without what does not
    /// belong there. An error means that the program must not start: it would use another sign-in.
    pub fn prepare(&self, command: &mut Command) -> Result<(), String> {
        if self.driver == CLAUDE {
            for name in OF_ANOTHER_CLAUDE {
                command.env_remove(name);
            }
            command.env("CLAUDE_CODE_ENTRYPOINT", "t3-code");
        }
        for (name, value) in &self.environment {
            match value {
                Some(value) => command.env(name, value),
                // The secret is not there, and an inherited value of the same name must not stand
                // in for it.
                None => command.env_remove(name),
            };
        }
        if let Some(home) = &self.home {
            let name = if self.driver == CLAUDE {
                "CLAUDE_CONFIG_DIR"
            } else {
                "CODEX_HOME"
            };
            command.env(name, home);
        }
        if let Some(own) = self.own_folder.as_ref().map(|own| absolute(own)) {
            let shared = self.home_folder();
            super::codex_home::prepare(&shared, &own).map_err(|error| {
                format!("The folder of this Codex account cannot be used: {error}.")
            })?;
            command.env("CODEX_HOME", own);
            let databases = self.variable("CODEX_SQLITE_HOME");
            if databases.is_none_or(|folder| folder.trim().is_empty()) {
                command.env("CODEX_SQLITE_HOME", shared);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_single_question_goes_where_the_account_says() {
        let account = |words: &str| {
            let config = json!({ "config": { "launchArgs": words } });
            read("a", CODEX, &config)
        };
        let codex = account(
            "-cmodel_provider=mine --profile work --yolo --enable hooks --enable=apps --enable fast --oss --config",
        );
        assert_eq!(
            codex.codex_arguments(false),
            [
                "-c=model_provider=mine",
                "--profile",
                "work",
                "--enable",
                "fast",
                "--oss"
            ]
        );
        assert_eq!(
            codex.codex_arguments(true),
            [
                "-c=model_provider=mine",
                "--profile",
                "work",
                "--enable",
                "hooks",
                "--enable",
                "fast"
            ]
        );
        let claude = account(r#"--settings '{"env":{"ANTHROPIC_BASE_URL":"x"}}' --chrome"#);
        assert_eq!(claude.claude_arguments(), ["--chrome"]);
        let folder = Path::new("/");
        let settings = claude.claude_settings(folder).unwrap();
        assert_eq!(settings["env"]["ANTHROPIC_BASE_URL"], "x");
        assert_eq!(
            account("--chrome").claude_settings(folder).unwrap(),
            json!({})
        );
        let error = account("--settings='{\"key\":\"s3cret'").claude_settings(folder);
        assert!(!error.unwrap_err().contains("s3cret"));
    }

    #[test]
    fn a_variable_takes_the_place_of_the_arguments() {
        let account = |driver, own: Value| {
            let config = json!({ "config": { "launchArgs": "--oss" }, "environment": [own] });
            read("a", driver, &config)
        };
        let own = |value: &str| json!({ "name": ARGUMENTS, "value": value });
        for (driver, own, everywhere, expected) in [
            (CODEX, own("-c 'a=b c'"), Some("--no"), vec!["-c", "a=b c"]),
            (
                CODEX,
                json!({}),
                Some("--profile x"),
                vec!["--profile", "x"],
            ),
            (CODEX, own(" "), Some("--no"), vec!["--oss"]),
            (CODEX, json!({}), None, vec!["--oss"]),
            (CLAUDE, own("--no"), Some("--no"), vec!["--oss"]),
        ] {
            let mut account = account(driver, own);
            account.take_arguments(everywhere);
            assert_eq!(account.arguments, expected);
        }
    }

    #[test]
    fn reads_accounts_and_their_environment() {
        let accounts = all(&json!({ "providerInstances": {
            "codex": { "driver": "codex", "enabled": false },
            "work": { "driver": "claudeAgent", "displayName": "Work",
                "config": { "homePath": "/w", "launchArgs": "--a 'b c' \"\"" },
                "environment": [{ "name": "KEY", "value": "v" }, { "name": "PATH" }] },
            "other": { "driver": "cursor" },
        }, "projectSettingsOverrides": {
            "p": { "providerInstances": { "codex": { "enabled": true }, "work": { "enabled": false } } },
        }}));
        let on = |project, id| is_on(&accounts, project, id);
        assert!(!on("q", "codex") && on("p", "codex") && on("q", "work") && !on("p", "work"));
        let ids: Vec<_> = accounts.iter().map(|account| account.id.as_str()).collect();
        assert_eq!(ids, ["codex", "claudeAgent", "work"]);
        assert!(!accounts[0].enabled && accounts[1].enabled);
        assert_eq!(accounts[2].arguments, ["--a", "b c", ""]);
        let mut command = Command::new("x");
        accounts[2].prepare(&mut command).unwrap();
        let set: std::collections::HashMap<_, _> = command.as_std().get_envs().collect();
        let of = |name: &str| set[std::ffi::OsStr::new(name)].and_then(|value| value.to_str());
        assert_eq!(
            (of("KEY"), of("CLAUDE_CONFIG_DIR")),
            (Some("v"), Some("/w"))
        );
        assert_eq!((of("PATH"), of("CLAUDECODE")), (None, None));
    }

    #[test]
    fn an_added_codex_account_keeps_its_sign_in_apart() {
        let folder = std::env::temp_dir().join(format!("slop-account-{}", crate::time::uuid()));
        let (shared, own) = (folder.join("shared"), folder.join("own"));
        let config = |own: &Path| json!({ "homePath": shared, "shadowHomePath": own });
        let mut accounts = all(&json!({ "providerInstances": {
            "codex": { "driver": "codex", "config": { "homePath": shared } },
            "work": { "driver": "codex", "config": config(&own) },
            "same": { "driver": "codex", "config": config(&shared) },
            "claude": { "driver": "claudeAgent", "config": { "shadowHomePath": own } },
        } }));
        let of = |id: &str| {
            accounts
                .iter()
                .position(|account| account.id == id)
                .unwrap()
        };
        let (first, work, same, claude) = (of("codex"), of("work"), of("same"), of("claude"));
        assert_eq!(accounts[first].home_folder(), accounts[work].home_folder());
        assert_ne!(
            accounts[first].sign_in_folder(),
            accounts[work].sign_in_folder()
        );
        assert_eq!(accounts[claude].own_folder, None);
        let mut command = Command::new("x");
        accounts[work].prepare(&mut command).unwrap();
        let set: std::collections::HashMap<_, _> = command.as_std().get_envs().collect();
        let of = |name: &str| set[std::ffi::OsStr::new(name)].map(PathBuf::from);
        assert_eq!(of("CODEX_HOME"), Some(own));
        assert_eq!(of("CODEX_SQLITE_HOME"), Some(shared.clone()));
        assert!(accounts[same].prepare(&mut Command::new("x")).is_err());
        accounts[work].arguments = vec!["--oss".to_owned()];
        accounts[work].name_plugins();
        accounts[first].name_plugins();
        assert_eq!(accounts[work].arguments[0], "-c");
        assert!(accounts[work].arguments[1].contains("own"));
        assert_eq!(accounts[work].arguments[2..], ["--oss"]);
        assert!(accounts[first].arguments.is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
