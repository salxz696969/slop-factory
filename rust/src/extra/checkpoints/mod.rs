//! Checkpoints: a snapshot of the files after each turn, what changed between two of them, and
//! going back. The originals are `CheckpointService.ts`, `GitVcsDriver.ts` and
//! `CheckpointDiffQuery.ts`.

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the core calls it around a turn, and when a thread goes back"
    )
)]
mod capture;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the core calls it around a turn, and when a thread goes back"
    )
)]
mod diff;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the core calls it around a turn, and when a thread goes back"
    )
)]
mod git;
mod order;
mod query;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the core calls it around a turn, and when a thread goes back"
    )
)]
mod restore;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the core calls it around a turn, and when a thread goes back"
    )
)]
pub mod service;

use crate::registry::Registry;

pub fn register(registry: &mut Registry) {
    query::register(registry);
}

#[cfg(test)]
mod tests {
    use super::capture::{Captured, capture};
    use super::diff::{ChangedFile, Comparison, changed_files};
    use super::restore::restore;
    use crate::db::Failure;
    use serde_json::{Value, json};
    use std::path::Path;

    async fn work(asked: &Value) -> Result<Value, Failure> {
        let text = |name: &str| asked[name].as_str().unwrap_or_default();
        let (cwd, to) = (Path::new(text("cwd")), text("to"));
        if text("op") == "restore" {
            restore(cwd, to, "refs/t3/test/pre-rewind", &[]).await?;
            return Ok(json!({}));
        }
        let files = match capture(cwd, to, asked["from"].as_str(), &[]).await? {
            Captured::Ready(Some(range)) if !range.unchanged => {
                changed_files(&Comparison::captured(cwd, range, &[])).await?
            }
            Captured::Ready(_) => Vec::new(),
            Captured::Unsupported => return Err("ignored".into()),
        };
        let files: Vec<_> = files.iter().map(ChangedFile::summary).collect();
        Ok(json!({ "files": files }))
    }

    /// Not a test by itself: `bench/check-checkpoints.mjs` runs this beside the original.
    #[tokio::test]
    #[ignore = "started by bench/check-checkpoints.mjs"]
    async fn answers_requests() {
        for line in std::io::stdin().lines() {
            let asked = serde_json::from_str(&line.unwrap()).unwrap();
            let answer = match work(&asked).await {
                Ok(answer) => json!({ "ok": answer }),
                Err(error) => json!({ "error": error.to_string() }),
            };
            println!("answer {answer}");
        }
    }
}
