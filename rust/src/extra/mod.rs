//! The rest of the server: what the web app and the agents use beside threads, files and the
//! terminal. Each part has a module, and each module says which methods it answers.

mod paths;
pub mod permissions;
pub mod process;
mod shell_command;
mod thread_lookups;

use crate::App;
use crate::auth::Session;
use crate::db::Failure;
use axum::Router;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// One request, as every module here gets it.
pub struct Call<'a> {
    pub app: &'a App,
    pub session: &'a Session,
    pub method: &'a str,
    pub payload: &'a Value,
}

/// The outer error is this server's own failure; the inner one is an answer the client knows.
pub type Outcome = Result<Result<String, Value>, Failure>;

/// The answer to input that does not fit its method.
pub fn invalid() -> Value {
    json!({ "_tag": "Die", "defect": { "name": "Error", "message": "Invalid input." } })
}

/// The input as its type. Everything the original refuses must be refused here too.
pub fn input<T: DeserializeOwned>(payload: &Value) -> Result<T, Value> {
    T::deserialize(payload).map_err(|_| invalid())
}

/// The answer to a method of one of these modules, or `None` when it belongs elsewhere. The
/// permission is checked here, before a module sees the call.
pub async fn answer(call: Call<'_>) -> Option<Outcome> {
    let part = PARTS
        .iter()
        .find(|(methods, _)| methods.contains(&call.method))
        .map(|(_, part)| part)?;
    if let Err(refused) = permissions::check(call.session, call.method, call.payload) {
        return Some(Ok(Err(refused)));
    }
    Some(match part {
        Part::ThreadLookups => thread_lookups::answer(&call).await,
    })
}

enum Part {
    ThreadLookups,
}

/// A new module adds its methods here, a name to `Part` and its call to `answer`.
const PARTS: &[(&[&str], Part)] = &[(thread_lookups::METHODS, Part::ThreadLookups)];

pub fn routes() -> Router<App> {
    Router::new().merge(shell_command::routes())
}
