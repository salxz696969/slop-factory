//! Where each module adds its own WebSocket methods, HTTP routes and shared state. Every method
//! and route names the scope it needs, and the check happens here, before the module runs.

use crate::App;
use crate::auth::Session;
use crate::db::Failure;
use crate::rpc::{Reply, failed};
use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::response::Response;
use axum::routing::{MethodFilter, on};
use futures_util::future::BoxFuture;
use serde_json::Value;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;

/// What a method answers: JSON text, or an error made with `rpc::failed`. An `Err(Failure)` is a
/// fault of the server: it is logged here and the client gets a plain "could not answer".
pub type Outcome = Result<Result<String, Value>, Failure>;

/// One WebSocket request.
pub struct Call {
    pub app: App,
    pub session: Arc<Session>,
    pub payload: Value,
    /// For streams: `reply.chunk(...)`. A method that only answers once can ignore it.
    pub reply: Reply,
}

impl Call {
    /// A text field of the payload, or an empty text.
    pub fn text(&self, name: &str) -> String {
        self.payload[name].as_str().unwrap_or_default().to_owned()
    }
}

#[allow(dead_code, reason = "for the modules that add routes")]
/// One HTTP request. `session` is there whenever the route names a scope.
pub struct Http {
    pub app: App,
    pub session: Option<Session>,
    pub request: Request<Body>,
}

/// The scopes a request needs, in order. Some depend on what is asked.
type Scopes = Arc<dyn Fn(&Value) -> Vec<&'static str> + Send + Sync>;
type Run = Arc<dyn Fn(Call) -> BoxFuture<'static, Outcome> + Send + Sync>;

pub struct Method {
    scopes: Scopes,
    run: Run,
}

#[derive(Default)]
pub struct Registry {
    methods: HashMap<&'static str, Method>,
    routes: Router<App>,
    shared: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
}

/// What stays after start-up: the methods and the state. The routes go to the web server.
#[derive(Clone)]
pub struct Modules {
    methods: Arc<HashMap<&'static str, Method>>,
    shared: Arc<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
}

impl Registry {
    pub fn method<F, R>(&mut self, name: &'static str, scope: &'static str, run: F)
    where
        F: Fn(Call) -> R + Send + Sync + 'static,
        R: Future<Output = Outcome> + Send + 'static,
    {
        self.method_with_scopes(name, move |_| vec![scope], run);
    }

    /// For what changes something. Once begun it goes to its end, also when the window that asked is
    /// closed: a command that is stored must also be carried out.
    pub fn lasting<F, R>(&mut self, name: &'static str, scope: &'static str, run: F)
    where
        F: Fn(Call) -> R + Send + Sync + 'static,
        R: Future<Output = Outcome> + Send + 'static,
    {
        self.method(name, scope, move |call| {
            let work = tokio::spawn(run(call));
            async move { work.await? }
        });
    }

    /// For a method whose scope depends on its payload.
    pub fn method_with_scopes<S, F, R>(&mut self, name: &'static str, scopes: S, run: F)
    where
        S: Fn(&Value) -> Vec<&'static str> + Send + Sync + 'static,
        F: Fn(Call) -> R + Send + Sync + 'static,
        R: Future<Output = Outcome> + Send + 'static,
    {
        let method = Method {
            scopes: Arc::new(scopes),
            run: Arc::new(move |call| Box::pin(run(call))),
        };
        assert!(
            self.methods.insert(name, method).is_none(),
            "{name} is registered twice"
        );
    }

    /// `scope` is `None` only for what anyone may see: the sign-in itself, or a signed address.
    pub fn route<F, R>(
        &mut self,
        method: MethodFilter,
        path: &str,
        scope: Option<&'static str>,
        run: F,
    ) where
        F: Fn(Http) -> R + Clone + Send + Sync + 'static,
        R: Future<Output = Response> + Send + 'static,
    {
        let handler = move |State(app): State<App>, request: Request<Body>| async move {
            let session = match scope {
                None => None,
                Some(scope) => match crate::sign_in(&app, request.headers()).await {
                    Ok(session) if session.allows(scope) => Some(session),
                    Ok(_) => return crate::scope_missing(scope),
                    Err(response) => return response,
                },
            };
            run(Http {
                app,
                session,
                request,
            })
            .await
        };
        let routes = std::mem::take(&mut self.routes);
        self.routes = routes.route(path, on(method, handler));
    }

    #[allow(dead_code, reason = "for the modules that keep state")]
    /// Keeps one value of a type for the whole run; `app.shared::<T>()` gives it back.
    pub fn share<T: Send + Sync + 'static>(&mut self, value: Arc<T>) {
        self.shared.insert(TypeId::of::<T>(), value);
    }

    pub fn finish(self) -> (Modules, Router<App>) {
        let modules = Modules {
            methods: Arc::new(self.methods),
            shared: Arc::new(self.shared),
        };
        (modules, self.routes)
    }
}

impl Modules {
    fn names(&self, session: &Session) -> Vec<&'static str> {
        let mut names: Vec<_> = self
            .methods
            .iter()
            .filter(|(_, method)| {
                (method.scopes)(&Value::Null)
                    .iter()
                    .all(|scope| session.allows(scope))
            })
            .map(|(name, _)| *name)
            .collect();
        names.sort_unstable();
        names
    }

    pub fn shared<T: Send + Sync + 'static>(&self) -> Arc<T> {
        self.shared
            .get(&TypeId::of::<T>())
            .and_then(|value| value.clone().downcast().ok())
            .expect("a module shares this at start-up")
    }

    pub async fn run(&self, name: &str, call: Call) -> Result<String, Value> {
        let Some(method) = self.methods.get(name) else {
            return Err(crate::rpc::defect("The Rust server does not do this yet."));
        };
        for scope in (method.scopes)(&call.payload) {
            if !call.session.allows(scope) {
                let mut error = crate::auth::scope_required(scope);
                error["_tag"] = "EnvironmentAuthorizationError".into();
                error["message"] =
                    format!("The authenticated token is missing required scope: {scope}.").into();
                return Err(failed(error));
            }
        }
        (method.run)(call).await.unwrap_or_else(|error| {
            // The reason stays here: it can name files or repeat stored text.
            eprintln!("{name} failed: {}", crate::db::reason(&error));
            Err(crate::rpc::defect(
                "The Rust server could not answer this request.",
            ))
        })
    }
}

pub fn register(registry: &mut Registry) {
    registry.method("slop.methods", "orchestration:read", |call| async move {
        let names = call.app.modules.names(&call.session);
        Ok(Ok(serde_json::to_string(&names)?))
    });
}
