//! Why a turn of Claude ended badly, in the words of the original (`ClaudeAdapter.ts`).

use super::turn::failure;
use crate::time;
use serde_json::{Value, json};

const LIMIT: &str = "Claude usage limit reached. Send the message again once the limit resets.";
const FULL: &str = "Claude stopped: the prompt exceeds the model's context window. Run /compact or start a new thread.";

/// The failure in the last message of a turn, or `None` when the turn went well. `limited` says
/// that Claude reported a used-up limit, and `resets` when it ends, in seconds since 1970.
pub fn why_failed(result: &Value, limited: bool, resets: Option<i64>) -> Option<Value> {
    let status = result["api_error_status"].as_i64();
    let reason = result["terminal_reason"].as_str();
    let hint = limited.then_some(LIMIT);
    let success = result["subtype"] == "success";
    let said = result["result"].as_str().unwrap_or_default().trim();
    let known = match status {
        Some(529) if success => Some("Claude API is overloaded (529). Try again shortly."),
        Some(429) if success => Some("Claude API rate limit reached. Try again later."),
        _ => {
            let own = reason == Some("api_error") && said.starts_with("API Error:");
            words(reason, hint.or(own.then_some(said)))
        }
    };
    // An answer that only mentions an error is still an answer.
    if success && known.is_none() && !(result["is_error"] == true && limited) {
        return None;
    }
    let errors = result["errors"].as_array().into_iter().flatten();
    let listed = errors
        .filter_map(Value::as_str)
        .find(|error| !error.starts_with("[ede_diagnostic]"));
    let message = listed.or(known).or(hint).unwrap_or(said);
    let message: String = message.chars().take(500).collect();
    let code = match (success, status) {
        (false, _) => result["subtype"].as_str().unwrap_or("error").to_owned(),
        (true, Some(status)) => format!("api_error_{status}"),
        (true, None) => reason.unwrap_or("sdk_result_error").to_owned(),
    };
    let limited = limited || status == Some(429);
    let mut out = failure(
        if limited {
            "usage_limit"
        } else {
            "provider_error"
        },
        Some(&code),
        if message.is_empty() {
            "Provider turn failed."
        } else {
            &message
        },
    );
    if matches!(status, Some(429 | 529)) {
        out["retryable"] = json!(true);
    }
    if let Some(at) = resets.filter(|_| limited) {
        out["resetAt"] = json!(time::iso(at * 1000));
    }
    Some(out)
}

fn words<'a>(reason: Option<&str>, hint: Option<&'a str>) -> Option<&'a str> {
    Some(match reason? {
        "api_error" => hint.unwrap_or("Claude gave up after repeated API errors."),
        "malformed_tool_use_exhausted" => "Claude gave up after repeated malformed tool calls.",
        "budget_exhausted" => "Claude stopped: the turn's token budget was exhausted.",
        "structured_output_retry_exhausted" => {
            "Claude could not produce the requested structured output."
        }
        "tool_deferred_unavailable" => {
            "Claude could not resume a deferred tool call: the tool is no longer available."
        }
        "turn_setup_failed" => "Claude could not start the turn.",
        // It also means a full context, and only a known limit says which.
        "blocking_limit" => hint.unwrap_or(FULL),
        "rapid_refill_breaker" => {
            "Claude stopped: the context refilled too quickly after compaction."
        }
        "prompt_too_long" => FULL,
        "image_error" => "Claude stopped: an image in the conversation could not be processed.",
        "model_error" => "Claude stopped: the model returned an error.",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_why_a_turn_failed() {
        let ok = json!({ "subtype": "success", "result": "API Error: is a common word", "terminal_reason": "completed" });
        assert!(why_failed(&ok, false, None).is_none());
        let error = json!({
            "subtype": "success", "is_error": true, "result": "API Error: 500 oops",
            "terminal_reason": "api_error", "api_error_status": 500,
        });
        let error = why_failed(&error, false, None).unwrap();
        assert_eq!(
            (&error["message"], &error["code"]),
            (&json!("API Error: 500 oops"), &json!("api_error_500"))
        );
        let limit = json!({ "subtype": "success", "is_error": true, "result": "limit", "terminal_reason": "blocking_limit" });
        let limit = why_failed(&limit, true, Some(0)).unwrap();
        assert_eq!(
            (&limit["class"], &limit["resetAt"]),
            (&json!("usage_limit"), &json!("1970-01-01T00:00:00.000Z"))
        );
        let full = json!({ "subtype": "success", "terminal_reason": "prompt_too_long" });
        assert_eq!(why_failed(&full, false, None).unwrap()["message"], FULL);
        let died = json!({ "subtype": "error_during_execution", "errors": ["[ede_diagnostic] x", "It broke"] });
        assert_eq!(
            why_failed(&died, false, None).unwrap()["message"],
            "It broke"
        );
    }
}
