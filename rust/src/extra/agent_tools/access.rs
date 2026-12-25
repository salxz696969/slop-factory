//! What an agent may do is what its own thread may do. The original is `threadAccess.ts`.

use super::tools::{Refusal, ToolCall, refuse};
use crate::db::Failure;
use rusqlite::OptionalExtension;
use serde_json::Value;

/// The thread that the agent works in, or why it may not use the tools (any more).
pub async fn calling_thread(call: &ToolCall) -> Result<Result<Value, Refusal>, Failure> {
    let id = call.caller.thread_id.clone();
    let found = call
        .app
        .db
        .read(move |connection| {
            let payload: Option<String> = connection
                .prepare_cached(
                    "SELECT payload_json FROM orchestration_v2_projection_threads
                     WHERE thread_id = ?1 AND deleted_at IS NULL",
                )?
                .query_row([id], |row| row.get(0))
                .optional()?;
            Ok(payload
                .map(|text| serde_json::from_str(&text))
                .transpose()?)
        })
        .await?;
    Ok(found.ok_or_else(|| refuse("thread_not_found", "The calling thread was not found.")))
}
