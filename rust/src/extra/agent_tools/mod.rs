//! The tools that the agents get from this server, over the Model Context Protocol. The original
//! is `apps/server/src/mcp`.

mod access;
mod browser;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the core gives a key to each agent it starts")
)]
pub mod credentials;
mod projects;
mod schema;
mod screen;
mod tools;
mod transport;

use crate::registry::Registry;
use axum::routing::MethodFilter;
use std::sync::Arc;

pub fn register(registry: &mut Registry) {
    browser::register_cli(registry);
    screen::register_cli(registry);
    registry.share(Arc::new(screen::Screen::default()));
    let credentials = Arc::new(credentials::Credentials::default());
    #[cfg(test)]
    tests::remember(&credentials);
    registry.share(credentials);
    registry.share(Arc::new(transport::Sessions::default()));
    // The endpoint checks its own keys, because agents have no session of a person.
    let methods = MethodFilter::POST
        .or(MethodFilter::DELETE)
        .or(MethodFilter::GET);
    registry.route(methods, "/mcp", None, transport::answer);
}

#[cfg(test)]
mod tests {
    use super::credentials::Credentials;
    use std::sync::{Arc, OnceLock};

    static CREDENTIALS: OnceLock<Arc<Credentials>> = OnceLock::new();

    pub fn remember(credentials: &Arc<Credentials>) {
        let _ = CREDENTIALS.set(credentials.clone());
    }

    /// Not a test by itself: `bench/check-agent-tools.mjs` asks this server what it also asks the
    /// original. Only here can a key be made without an agent.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "started by bench/check-agent-tools.mjs"]
    async fn serves_an_agent() {
        let variable = |name| std::env::var(name).unwrap();
        let options = crate::Options {
            data_dir: variable("TRIAL_DATA").into(),
            port: variable("TRIAL_PORT").parse().unwrap(),
            trusted_origins: Vec::new(),
        };
        let server = tokio::spawn(crate::serve(options, |_| {}, std::future::pending()));
        while CREDENTIALS.get().is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let (thread, instance) = (variable("TRIAL_THREAD"), variable("TRIAL_INSTANCE"));
        let key = CREDENTIALS
            .get()
            .unwrap()
            .issue(&thread, &instance, false, true);
        println!("key {}", key.authorization);
        server.await.unwrap().unwrap();
    }
}
