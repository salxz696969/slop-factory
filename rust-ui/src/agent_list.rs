//! The agents that this app knows: which of them the computer has, installing one, and the one that is ready to use.

use crate::app::{App, Topic};
use serde_json::{Value, json};
use slop_factory_server::agents::{self, Agent};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct AgentList {
    /// Whether the program of an agent is here, as the server saw it last.
    here: HashMap<String, bool>,
    asked: bool,
    installing: HashSet<&'static str>,
    problems: HashMap<&'static str, String>,
}

/// What a person can do next with an agent.
#[derive(Clone, Debug, PartialEq)]
pub enum Stand {
    /// The server did not say it yet.
    Unknown,
    Missing,
    Installing,
    /// Its program is here, but the app does not use it yet.
    Here,
    /// Its account waits for a sign-in.
    SignedOut(String),
    /// Nobody knows yet whether it is signed in.
    Checking,
    Ready,
}

impl App {
    /// Asks which agents are here, once for each time that a list of them opens.
    pub fn look_for_agents(&mut self) {
        self.agents.asked = true;
        self.ask("agents.list", json!({}), Topic::Agents);
    }

    /// The same, when nobody asked yet.
    pub fn want_agents(&mut self) {
        if !self.agents.asked && self.connected {
            self.look_for_agents();
        }
    }

    pub fn hear_agents(&mut self, outcome: Result<Value, String>) {
        let Ok(Value::Array(all)) = outcome else {
            // The next list asks again.
            self.agents.asked = false;
            return;
        };
        let one = |one: &Value| Some((one["driver"].as_str()?.to_owned(), one["installed"] == true));
        self.agents.here = all.iter().filter_map(one).collect();
    }

    /// Whether the program of an agent is missing. `false` while nobody knows.
    pub fn is_agent_missing(&self, driver: &str) -> bool {
        self.agents.here.get(driver) == Some(&false)
    }

    pub fn is_agent_installing(&self, driver: &str) -> bool {
        self.agents.installing.contains(driver)
    }

    /// Why an agent could not be installed the last time.
    pub fn agent_problem(&self, driver: &str) -> Option<&str> {
        self.agents.problems.get(driver).map(String::as_str)
    }

    /// Installs an agent with the command of its maker.
    pub fn install_agent(&mut self, agent: &'static Agent) {
        if agent.install_here().is_none() || !self.agents.installing.insert(agent.driver) {
            return;
        }
        self.agents.problems.remove(agent.driver);
        self.ask("agents.install", json!({ "driver": agent.driver }), Topic::AgentInstalled(agent.driver));
    }

    pub fn hear_agent_installed(&mut self, driver: &'static str, outcome: Result<Value, String>) {
        self.agents.installing.remove(driver);
        match outcome {
            Ok(_) => {
                self.agents.here.insert(driver.to_owned(), true);
                // Who installs an agent here wants to use it here.
                self.add_agent(driver);
            }
            Err(problem) => drop(self.agents.problems.insert(driver, problem)),
        }
        self.look_for_agents();
    }

    /// The first account of an agent. Those that are always in the list have one without being added.
    pub fn account_of_agent(&self, driver: &str) -> Option<String> {
        let own = self.config.settings["providerInstances"].as_object();
        let mut added = own.into_iter().flatten().filter(|(_, one)| one["driver"] == driver).map(|(id, _)| id);
        let usual = || crate::accounts::ALWAYS.contains(&driver).then(|| driver.to_owned());
        usual().or_else(|| added.next().cloned())
    }

    /// Puts an agent into the list of accounts, unless it is there.
    pub fn add_agent(&mut self, driver: &str) {
        if self.account_of_agent(driver).is_some() {
            return;
        }
        let instance = json!({ "driver": driver, "enabled": true });
        let mutation = json!({ "operation": "create", "instanceId": driver, "instance": instance });
        let payload = json!({ "patch": {}, "providerInstanceMutation": mutation });
        self.ask("server.updateSettings", payload, Topic::Action("The agent was not added"));
    }

    pub fn stand_of(&self, agent: &Agent) -> Stand {
        if self.is_agent_installing(agent.driver) {
            return Stand::Installing;
        }
        match self.agents.here.get(agent.driver) {
            None => return Stand::Unknown,
            Some(false) => return Stand::Missing,
            Some(true) => {}
        }
        let Some(id) = self.account_of_agent(agent.driver) else { return Stand::Here };
        let Some(provider) = self.config.provider(&id).filter(|it| it["installed"] == true) else {
            return Stand::Checking;
        };
        match provider["auth"]["status"].as_str() {
            Some("unauthenticated") => Stand::SignedOut(id),
            Some("authenticated") => Stand::Ready,
            _ if provider["status"] == "ready" => Stand::Ready,
            _ if provider["setup"]["canAuthenticate"] == true => Stand::SignedOut(id),
            _ => Stand::Checking,
        }
    }

    /// What `slop agents` says, after starting to install one when it names one.
    pub fn cli_agents(&mut self, install: Option<&str>) -> Result<Value, String> {
        if let Some(driver) = install {
            let agent = agents::of(driver).filter(|agent| agent.driver != agents::OTHER);
            let agent = agent.ok_or_else(|| format!("There is no agent {driver}. Run slop agents to list them."))?;
            if agent.install_here().is_none() {
                return Err(format!("{} is installed from its page: {}", agent.name, agent.page));
            }
            self.install_agent(agent);
        }
        self.look_for_agents();
        let all = agents::ALL.iter().filter(|agent| agent.driver != agents::OTHER);
        Ok(all
            .map(|agent| {
                let state = match self.stand_of(agent) {
                    Stand::Unknown | Stand::Checking => "checking",
                    Stand::Missing => "missing",
                    Stand::Installing => "installing",
                    Stand::Here => "installed",
                    Stand::SignedOut(_) => "signed out",
                    Stand::Ready => "ready",
                };
                json!({
                    "id": agent.driver, "name": agent.name, "about": agent.about, "state": state,
                    "problem": self.agent_problem(agent.driver), "install": agent.install_here(), "page": agent.page,
                })
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    fn stand(app: &App, driver: &str) -> Stand {
        app.stand_of(agents::of(driver).unwrap())
    }

    #[test]
    fn an_agent_is_installed_added_and_then_waits_for_its_sign_in() {
        let (mut app, mut wire) = fake::window();
        app.want_agents();
        app.want_agents();
        assert_eq!(stand(&app, "qwen"), Stand::Unknown);
        let list = json!([{ "driver": "qwen", "installed": false }, { "driver": "codex", "installed": true }]);
        app.finish(wire.asked("agents.list").0, Ok(list));
        assert_eq!((stand(&app, "qwen"), stand(&app, "codex")), (Stand::Missing, Stand::Checking));

        let qwen = agents::of("qwen").unwrap();
        app.install_agent(qwen);
        app.install_agent(qwen);
        assert_eq!(stand(&app, "qwen"), Stand::Installing);
        app.finish(wire.asked("agents.install").0, Err("No network.".into()));
        assert_eq!((stand(&app, "qwen"), app.agent_problem("qwen")), (Stand::Missing, Some("No network.")));

        app.install_agent(qwen);
        assert_eq!(app.agent_problem("qwen"), None);
        app.finish(wire.asked("agents.install").0, Ok(Value::Null));
        assert_eq!(stand(&app, "qwen"), Stand::Here);
        let (_, payload) = wire.asked("server.updateSettings");
        assert_eq!(payload["providerInstanceMutation"]["instanceId"], "qwen");

        app.config.settings = json!({ "providerInstances": { "qwen": { "driver": "qwen" } } });
        assert_eq!(stand(&app, "qwen"), Stand::Checking);
        app.config.providers = vec![json!({
            "instanceId": "qwen", "driver": "qwen", "installed": true, "auth": { "status": "unauthenticated" },
        })];
        assert_eq!(stand(&app, "qwen"), Stand::SignedOut("qwen".into()));
        app.config.providers[0]["auth"]["status"] = "authenticated".into();
        assert_eq!(stand(&app, "qwen"), Stand::Ready);
        assert!(app.cli_agents(Some("nobody")).is_err());
    }
}
