//! `/feedback`: Codex sends the conversation of a thread and its own logs to OpenAI. Only when the
//! person asks for it.

use super::{Agent, Core};
use crate::db::Failure;
use crate::registry::{Call, Registry};
use crate::rpc::failed;
use serde_json::json;

pub fn register(registry: &mut Registry) {
    registry.lasting(
        "provider.uploadFeedback",
        "orchestration:operate",
        |call| async move {
            let thread = call.text("threadId");
            Ok(send(&call, &thread).await.map_err(|cause| {
                failed(json!({
                    "_tag": "ProviderUploadFeedbackError",
                    "threadId": thread,
                    "cause": cause.to_string(),
                }))
            }))
        },
    );
}

async fn send(call: &Call, thread: &str) -> Result<String, Failure> {
    let core = call.app.shared::<Core>();
    // The upload can take long, and must not keep the thread from being stopped.
    let agent = match core.slot(thread).lock().await.as_ref() {
        Some(Agent::Codex(conversation)) => Some(conversation.clone()),
        Some(Agent::Acp(_)) => return Err("This agent does not support feedback uploads.".into()),
        Some(Agent::Claude(_)) => {
            return Err("Provider 'claudeAgent' does not support feedback uploads.".into());
        }
        None => None,
    };
    let Some(conversation) = agent else {
        let thread = thread.to_owned();
        let ran = call.app.db.read(move |tx| {
            Ok(tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM orchestration_v2_projection_provider_threads
                 WHERE thread_id = ?1 AND provider_session_id IS NOT NULL)",
                [&thread],
                |row| row.get::<_, bool>(0),
            )?)
        });
        return Err(if ran.await? {
            "The provider session is no longer running. Send a message first."
        } else {
            "No provider session has run in this thread yet."
        }
        .into());
    };
    let reason = call.text("reason");
    let reason = Some(reason.trim()).filter(|reason| !reason.is_empty());
    let id = conversation.send_feedback(reason).await?;
    Ok(json!({ "feedbackId": id }).to_string())
}
