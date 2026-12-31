//! The tools themselves: what an agent is told about each, and who answers it.

use super::browser;
use super::credentials::Caller;
use super::projects;
use super::schema;
use super::screen;
use crate::App;
use crate::db::Failure;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

/// What a tool gets. Its arguments already fit its schema.
pub struct ToolCall {
    pub app: App,
    pub caller: Arc<Caller>,
    pub arguments: Value,
}

/// An answer that says no, in a form that the agent can act on.
#[derive(Debug)]
pub struct Refusal {
    pub(super) code: &'static str,
    pub(super) message: String,
}

pub fn refuse(code: &'static str, message: impl Into<String>) -> Refusal {
    Refusal {
        code,
        message: message.into(),
    }
}

/// The field of an answer that holds a PNG in base64. The agent gets it as a picture.
pub const IMAGE: &str = "$image";

/// The outer error is a fault of this server. The agent learns only that it happened.
pub type Answer = Result<Result<Value, Refusal>, Failure>;
type Run = fn(ToolCall) -> BoxFuture<'static, Answer>;

struct Tool {
    about: Value,
    run: Run,
}

/// The descriptions that the original gives, one per line. `bench/agent-tools.mjs` writes the
/// file. A tool that nobody answers here is left out, so an agent does not count on it.
const DESCRIPTIONS: &str = include_str!("tools.jsonl");

macro_rules! run {
    ($function:path) => {
        |call| Box::pin($function(call))
    };
}

const ANSWERED: &[(&str, Run)] = &[
    ("t3_project_list", run!(projects::list)),
    ("t3_project_read", run!(projects::read)),
    ("preview_status", run!(browser::status)),
    ("preview_open", run!(browser::open)),
    ("preview_navigate", run!(browser::navigate)),
    ("preview_snapshot", run!(browser::snapshot)),
    ("preview_act", run!(browser::act)),
    ("preview_evaluate", run!(browser::evaluate)),
    ("preview_wait_for", run!(browser::wait_for)),
    ("screen_view", run!(screen::view)),
    ("screen_click", run!(screen::click)),
    ("screen_scroll", run!(screen::scroll)),
    ("screen_type", run!(screen::type_text)),
    ("screen_keys", run!(screen::press)),
    ("screen_focus", run!(screen::focus)),
    ("screen_release", run!(screen::release)),
];

static TOOLS: LazyLock<Vec<(&str, Tool)>> = LazyLock::new(|| {
    let answered: HashMap<&str, Run> = ANSWERED.iter().copied().collect();
    DESCRIPTIONS
        .lines()
        .filter_map(|line| {
            let about: Value = serde_json::from_str(line).ok()?;
            let name = about["name"].as_str()?;
            let (name, run) = answered.get_key_value(name)?;
            Some((*name, Tool { about, run: *run }))
        })
        .collect()
});

/// Whether an agent with this key gets to see a tool, and so to call it.
fn offered(name: &str, caller: &Caller) -> bool {
    let browser = name.starts_with("preview_") || name.starts_with("t3_preview_");
    // The screen is the person's own: only on Windows and a Mac, and never for a helper of an agent.
    let screen = name.starts_with("screen_");
    if screen {
        return slop_factory_screen::WORKS && !caller.subagent;
    }
    caller.browser || !(browser || name == "html_preview")
}

pub fn list(caller: &Caller) -> Vec<&'static Value> {
    TOOLS
        .iter()
        .filter(|(name, _)| offered(name, caller))
        .map(|(_, tool)| &tool.about)
        .collect()
}

/// `Err` for a call that is wrong in itself, with the message for the agent.
pub async fn call(
    app: App,
    caller: Arc<Caller>,
    name: &str,
    arguments: Value,
) -> Result<Value, String> {
    let tool = TOOLS
        .iter()
        .find(|(known, _)| *known == name && offered(known, &caller))
        .map(|(_, tool)| tool)
        .ok_or_else(|| format!("Tool '{name}' not found"))?;
    schema::validate(&tool.about["inputSchema"], &arguments)
        .map_err(|wrong| format!("Invalid parameters for tool '{name}': {wrong}"))?;
    let call = ToolCall {
        app,
        caller,
        arguments,
    };
    let refusal = match (tool.run)(call).await {
        Ok(Ok(mut value)) => {
            let image = value
                .as_object_mut()
                .and_then(|fields| fields.remove(IMAGE));
            let mut content = vec![json!({ "type": "text", "text": value.to_string() })];
            content.extend(
                image.map(|data| json!({ "type": "image", "data": data, "mimeType": "image/png" })),
            );
            return Ok(json!({
                "content": content,
                "structuredContent": value,
                "isError": false,
            }));
        }
        Ok(Err(refusal)) => refusal,
        Err(error) => {
            // The reason stays here: it can name files or repeat stored text.
            eprintln!("{name} failed: {}", crate::db::reason(&error));
            refuse(
                "orchestration_error",
                "The operation could not be completed.",
            )
        }
    };
    let text = json!({
        "_tag": "OrchestratorMcpFailure",
        "code": refusal.code,
        "message": refusal.message,
    });
    Ok(json!({
        "_meta": {
            "website.effect/toolError": { "kind": "failure", "tag": "OrchestratorMcpFailure" },
        },
        "content": [{ "type": "text", "text": text.to_string() }],
        "isError": true,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_answered_tool_has_a_description() {
        assert_eq!(TOOLS.len(), ANSWERED.len());
    }

    #[test]
    fn browser_tools_need_a_key_that_allows_them() {
        let mut caller = Caller {
            thread_id: "t".into(),
            provider_instance_id: "claude".into(),
            session_id: "s".into(),
            subagent: false,
            browser: false,
        };
        assert!(offered("t3_project_list", &caller));
        for name in ["preview_open", "t3_preview_list", "html_preview"] {
            assert!(!offered(name, &caller));
        }
        caller.browser = true;
        assert!(offered("preview_open", &caller));
    }
}
