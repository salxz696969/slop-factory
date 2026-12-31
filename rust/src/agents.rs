//! The agents that this app knows: how each one is called, installed, started and signed in.

/// How this app talks with an agent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// Claude Code and Codex have their own ways.
    Own,
    /// The Agent Client Protocol, with these arguments.
    Acp(&'static [&'static str]),
}

#[derive(Debug, PartialEq)]
pub struct Agent {
    pub driver: &'static str,
    pub name: &'static str,
    /// What the agent is, in a few words.
    pub about: &'static str,
    pub binary: &'static str,
    pub way: Way,
    /// The command of its maker that installs it, on macOS and Linux.
    pub install: &'static str,
    /// The same in PowerShell. Without one, only its page helps.
    pub install_windows: &'static str,
    pub page: &'static str,
    /// The words after the program that sign in, when the protocol offers no way itself.
    pub login: &'static [&'static str],
    /// The words that sign out.
    pub logout: &'static [&'static str],
}

/// The driver of an agent that the person describes, with a program and arguments of their own.
pub const OTHER: &str = "acp";

const fn acp(
    driver: &'static str,
    name: &'static str,
    about: &'static str,
    binary: &'static str,
    words: &'static [&'static str],
) -> Agent {
    Agent {
        driver,
        name,
        about,
        binary,
        way: Way::Acp(words),
        install: "",
        install_windows: "",
        page: "",
        login: &[],
        logout: &[],
    }
}

/// The most used ones first.
pub static ALL: [Agent; 19] = [
    Agent {
        driver: "claudeAgent",
        name: "Claude",
        about: "Claude Code by Anthropic",
        binary: "claude",
        way: Way::Own,
        install: "curl -fsSL https://claude.ai/install.sh | bash",
        install_windows: "irm https://claude.ai/install.ps1 | iex",
        page: "https://code.claude.com/docs/en/setup",
        login: &["auth", "login"],
        logout: &["auth", "logout"],
    },
    Agent {
        driver: "codex",
        name: "Codex",
        about: "Codex by OpenAI",
        binary: "codex",
        way: Way::Own,
        install: "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        install_windows: "irm https://chatgpt.com/codex/install.ps1 | iex",
        page: "https://developers.openai.com/codex/cli",
        login: &["login"],
        logout: &["logout"],
    },
    Agent {
        install: "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        install_windows: "irm https://antigravity.google/cli/install.ps1 | iex",
        page: "https://antigravity.google/docs/install/",
        login: &["login"],
        ..acp(
            "antigravity",
            "Google",
            "Antigravity by Google",
            "agy",
            &["acp"],
        )
    },
    Agent {
        install: "curl -fsSL https://gh.io/copilot-install | bash",
        install_windows: "winget install GitHub.Copilot",
        page: "https://github.com/features/copilot/cli",
        login: &["login"],
        ..acp(
            "copilot",
            "Copilot",
            "Copilot CLI by GitHub",
            "copilot",
            &["--acp"],
        )
    },
    Agent {
        install: "curl -fsSL https://cursor.com/install | bash",
        install_windows: "irm 'https://cursor.com/install?win32=true' | iex",
        page: "https://cursor.com/cli",
        login: &["login"],
        logout: &["logout"],
        ..acp(
            "cursor",
            "Cursor",
            "Cursor's agent",
            "cursor-agent",
            &["acp"],
        )
    },
    Agent {
        install: "npm install -g @google/gemini-cli",
        install_windows: "npm install -g @google/gemini-cli",
        page: "https://geminicli.com",
        ..acp(
            "gemini",
            "Gemini CLI",
            "Google's open agent",
            "gemini",
            &["--acp"],
        )
    },
    Agent {
        install: "curl -fsSL https://opencode.ai/v2/install | bash",
        install_windows: "winget install --id Anomaly.OpenCode",
        page: "https://opencode.ai",
        login: &["auth", "login"],
        ..acp(
            "opencode",
            "OpenCode",
            "Open, with any model",
            "opencode",
            &["acp"],
        )
    },
    Agent {
        install: "npm install -g @xai-official/grok",
        install_windows: "npm install -g @xai-official/grok",
        page: "https://x.ai/cli",
        login: &["login"],
        logout: &["logout"],
        ..acp(
            "grok",
            "Grok",
            "Grok Build by xAI",
            "grok",
            &["agent", "stdio"],
        )
    },
    Agent {
        install: "npm install -g @qwen-code/qwen-code",
        install_windows: "npm install -g @qwen-code/qwen-code",
        page: "https://qwenlm.github.io/qwen-code-docs",
        ..acp("qwen", "Qwen", "Qwen Code by Alibaba", "qwen", &["--acp"])
    },
    Agent {
        install: "curl -fsSL https://code.kimi.ai/kimi-code/install.sh | bash",
        install_windows: "irm https://code.kimi.ai/kimi-code/install.ps1 | iex",
        page: "https://moonshotai.github.io/kimi-code",
        login: &["login"],
        ..acp("kimi", "Kimi", "Kimi Code by Moonshot", "kimi", &["acp"])
    },
    Agent {
        install: "npm install -g cline",
        install_windows: "npm install -g cline",
        page: "https://cline.bot/cli",
        login: &["auth"],
        ..acp(
            "cline",
            "Cline",
            "Open, with any model",
            "cline",
            &["--acp"],
        )
    },
    Agent {
        install: "npm install -g @kilocode/cli",
        install_windows: "npm install -g @kilocode/cli",
        page: "https://kilo.ai",
        login: &["auth"],
        ..acp("kilo", "Kilo", "Open, with any model", "kilo", &["acp"])
    },
    Agent {
        install: "npm install -g droid",
        install_windows: "npm install -g droid",
        page: "https://factory.ai/product/cli",
        ..acp(
            "droid",
            "Droid",
            "Droid by Factory",
            "droid",
            &["exec", "--output-format", "acp-daemon"],
        )
    },
    Agent {
        install: "curl -fsSL https://cli.kiro.dev/install | bash",
        install_windows: "irm https://cli.kiro.dev/install.ps1 | iex",
        page: "https://kiro.dev/cli",
        login: &["login"],
        logout: &["logout"],
        ..acp("kiro", "Kiro", "Kiro by Amazon", "kiro-cli", &["acp"])
    },
    Agent {
        install: "npm install -g @augmentcode/auggie",
        install_windows: "npm install -g @augmentcode/auggie",
        page: "https://www.augmentcode.com",
        login: &["auth", "login"],
        logout: &["auth", "logout"],
        ..acp(
            "auggie",
            "Auggie",
            "Auggie by Augment Code",
            "auggie",
            &["--acp"],
        )
    },
    Agent {
        install: "curl -LsSf https://mistral.ai/vibe/install.sh | bash",
        page: "https://mistral.ai/products/vibe",
        ..acp("vibe", "Vibe", "Vibe by Mistral", "vibe-acp", &[])
    },
    Agent {
        install: "curl -fsSL https://junie.jetbrains.com/install.sh | bash",
        install_windows: "irm https://junie.jetbrains.com/install.ps1 | iex",
        page: "https://junie.jetbrains.com",
        ..acp(
            "junie",
            "Junie",
            "Junie by JetBrains",
            "junie",
            &["--acp=true"],
        )
    },
    Agent {
        install: "curl -fsSL https://github.com/aaif-goose/goose/releases/download/stable/download_cli.sh | CONFIGURE=false bash",
        page: "https://block.github.io/goose",
        login: &["configure"],
        ..acp("goose", "Goose", "Open, with any model", "goose", &["acp"])
    },
    acp(OTHER, "Other agent", "Any agent that speaks ACP", "", &[]),
];

pub fn of(driver: &str) -> Option<&'static Agent> {
    ALL.iter().find(|agent| agent.driver == driver)
}

impl Agent {
    /// What installs it on this computer, if one command does.
    pub fn install_here(&self) -> Option<&'static str> {
        let command = if cfg!(windows) {
            self.install_windows
        } else {
            self.install
        };
        (!command.is_empty()).then_some(command)
    }

    pub fn speaks_acp(&self) -> bool {
        matches!(self.way, Way::Acp(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_agent_can_be_started_and_found() {
        for (place, agent) in ALL.iter().enumerate() {
            assert_eq!(
                ALL.iter().position(|one| one.driver == agent.driver),
                Some(place)
            );
            if agent.driver != OTHER {
                assert!(!agent.binary.is_empty() && agent.page.starts_with("https://"));
                let safe =
                    |command: &str| !command.contains("sudo") && !command.contains("http://");
                assert!(safe(agent.install) && safe(agent.install_windows));
            }
        }
    }
}
