//! Orionjs in Rust.
//!
//! The Rust binary is the process that receives the traffic, claims the jobs and consumes the
//! events. Routes, jobs and echoes declared here run in Rust; everything else goes to the
//! Orionjs app, which runs as a worker behind a unix socket. Move a controller to Rust and it
//! stops reaching Node, with no other change.
//!
//! ```no_run
//! use orionrs::prelude::*;
//!
//! async fn hello() -> Json<serde_json::Value> {
//!     Json(serde_json::json!({"hello": "rust"}))
//! }
//!
//! #[tokio::main]
//! async fn main() -> Result<(), orionrs::StartError> {
//!     App::new()
//!         .routes(Router::new().route("/hello", get(hello)))
//!         .node(Node::command("node .orion/build/index.js"))
//!         .run()
//!         .await
//! }
//! ```

mod auth;
mod complete;
mod fallback;
pub mod logging;

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::OnceLock;

use axum::extract::Request;
use axum::response::IntoResponse;
use axum::routing::Route;
use axum::{Extension, Router};
use tower::{Layer, Service};
use tower_http::trace::{DefaultOnFailure, TraceLayer};

pub use auth::{Jwt, JwtConfig};
pub use jsonwebtoken;
pub use orionrs_core::node::Node;
pub use orionrs_core::{Error, Result, ResultExt, ValidationCode, Validator, extract, js, validation};
pub use {
    axum, orionrs_echoes as echoes, orionrs_env as env, orionrs_jobs as jobs,
    orionrs_mongo as mongo, tokio,
};
pub use orionrs_echoes::orionrs_pulse as pulse;

use orionrs_core::node::{NodeClient, NodeProcess};
use orionrs_echoes::{Echoes, EchoesHandle};
use orionrs_jobs::{Jobs, JobsHandle};

pub mod prelude {
    pub use crate::echoes::{BatchItem, EchoEvent, EchoRequest, Echoes, EventContext, EventOptions};
    pub use crate::jobs::{EventJob, Job, JobContext, Jobs, RecurrentJob, ScheduleOptions};
    pub use crate::mongo::{Id, IdPrefix, InsertExt};
    pub use crate::{App, Error, Jwt, JwtConfig, Node, Result, ResultExt, Validator, env};
    pub use crate::extract::{Json, Path, QsQuery, Query};
    pub use axum::extract::State;
    pub use axum::routing::{delete, get, patch, post, put};
    pub use axum::{Router, response::IntoResponse};
}

static ENV: OnceLock<orionrs_env::Env> = OnceLock::new();

/// The app's env file (`ORION_ENV_FILE_PATH` + `ORION_ENV_SECRET_KEY`), read once.
///
/// # Panics
/// If the env file can't be read or decrypted.
#[expect(clippy::expect_used, reason = "documented panic: the host can't run without its env file")]
pub fn env() -> &'static orionrs_env::Env {
    ENV.get_or_init(|| orionrs_env::Env::load().expect("Unable to load the Orionjs env file"))
}

#[derive(Debug)]
pub struct StartError(String);

impl std::fmt::Display for StartError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for StartError {}

impl From<std::io::Error> for StartError {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

impl From<Error> for StartError {
    fn from(error: Error) -> Self {
        Self(error.to_string())
    }
}

type RouterLayer = Box<dyn FnOnce(Router) -> Router + Send + Sync>;

#[derive(Default)]
pub struct App {
    router: Router,
    node: Option<Node>,
    jwt: Option<JwtConfig>,
    jobs: Vec<Jobs>,
    echoes: Option<Echoes>,
    layers: Vec<RouterLayer>,
    fallback: Option<axum::routing::MethodRouter>,
    complete_requests: bool,
}

impl std::fmt::Debug for App {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("App").finish_non_exhaustive()
    }
}

impl App {
    pub fn new() -> Self {
        Self::default()
    }

    /// Routes handled in Rust. Call it as many times as needed.
    pub fn routes(mut self, router: Router) -> Self {
        self.router = self.router.merge(router);
        self
    }

    /// The Orionjs app that handles everything else.
    pub fn node(mut self, node: Node) -> Self {
        self.node = Some(node);
        self
    }

    /// Enables the [`Jwt`] extractor. Without it, `jwt_secret` from the env file is used if set.
    pub fn jwt(mut self, config: JwtConfig) -> Self {
        self.jwt = Some(config);
        self
    }

    /// Jobs claimed and run by this host. Jobs the Orionjs app defines and these don't are
    /// claimed here too and run in Node.
    ///
    /// Call it again for separate pools, each `Jobs` with its own workers (`JobsConfig`), like
    /// several `startWorkers` in dogs: a long job in one pool doesn't take the workers of the
    /// others. Each pool claims only its own jobs; the first also runs the Orionjs app's.
    pub fn jobs(mut self, jobs: Jobs) -> Self {
        self.jobs.push(jobs);
        self
    }

    /// Echoes handled by this host. Event echoes the Orionjs app defines and these don't are
    /// consumed here too and delivered to Node; other requests are forwarded to Node.
    pub fn echoes(mut self, echoes: Echoes) -> Self {
        self.echoes = Some(echoes);
        self
    }

    /// A middleware for every request: the Rust routes, the echoes requests and what goes to
    /// the Orionjs app. Like [`Router::layer`], the last one added runs first. Use it for CORS,
    /// compression or checks every route needs.
    ///
    /// ```no_run
    /// # use orionrs::prelude::*;
    /// use axum::middleware::{self, Next};
    /// use axum::response::Response;
    ///
    /// async fn powered_by(request: axum::extract::Request, next: Next) -> Response {
    ///     let mut response = next.run(request).await;
    ///     response.headers_mut().insert("x-powered-by", "orionrs".parse().unwrap());
    ///     response
    /// }
    ///
    /// let app = App::new().layer(middleware::from_fn(powered_by));
    /// ```
    pub fn layer<L>(mut self, layer: L) -> Self
    where
        L: Layer<Route> + Clone + Send + Sync + 'static,
        L::Service: Service<Request> + Clone + Send + Sync + 'static,
        <L::Service as Service<Request>>::Response: IntoResponse + 'static,
        <L::Service as Service<Request>>::Error: Into<Infallible> + 'static,
        <L::Service as Service<Request>>::Future: Send + 'static,
    {
        self.layers.push(Box::new(move |router: Router| router.layer(layer)));
        self
    }

    /// Finishes every request even when the client leaves, like Node, where a resolver's or an
    /// echo's promise runs to the end. Otherwise, as in any axum app, a request whose
    /// connection closes (the client went away, a load balancer or an echoes caller timed out)
    /// stops at its next `await`, which can leave writes half done. Each request (routes,
    /// GraphQL, echoes requests) then runs in its own task, and on shutdown the host waits for
    /// them before stopping jobs, echoes and Orionjs.
    pub fn complete_requests(mut self) -> Self {
        self.complete_requests = true;
        self
    }

    /// What answers the requests no route does, instead of the Orionjs app or a 404. Use it for
    /// catch-all paths, like a short link at `/{identifier}`.
    pub fn fallback<H, T>(mut self, handler: H) -> Self
    where
        H: axum::handler::Handler<T, ()>,
        T: 'static,
    {
        self.fallback = Some(axum::routing::any(handler));
        self
    }

    /// Serves on `http_port` / `PORT` (default 3000) until SIGINT or SIGTERM. Then it drains
    /// requests, waits for running jobs and echoes, and stops Orionjs. Returns an error if
    /// Orionjs exits by itself.
    pub async fn run(self) -> Result<(), StartError> {
        logging::init();
        let port = env()
            .get("http_port", "PORT")
            .and_then(|port| port.parse::<u16>().ok())
            .unwrap_or(3000);
        let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;

        let mut services = Vec::new();
        if !self.jobs.is_empty() {
            services.push("jobs");
        }
        // Without Pulse, Rust only answers requests and the app keeps consuming its events.
        if self.echoes.as_ref().is_some_and(Echoes::has_pulse) {
            services.push("echoes");
        }
        let (node, exited) = match Node::resolve(self.node) {
            Some(node) => {
                let (process, exited) = NodeProcess::start(&node, &services)?;
                (Some(process), Some(exited))
            }
            None => (None, None),
        };
        let client = node.as_ref().map(NodeProcess::client);
        let controllers = match Controllers::start(self.jobs, self.echoes, client.as_ref()).await {
            Ok(controllers) => controllers,
            Err(error) => {
                if let Some(node) = node {
                    node.stop().await;
                }
                return Err(error.into());
            }
        };

        let mut router = self.router;
        if let Some(echoes_router) = controllers.echoes_router.clone() {
            router = router.merge(echoes_router);
        }
        let jwt = self.jwt.or_else(|| JwtConfig::from_env(env()));
        let fallbacks = fallback::Fallbacks { node: client, handler: self.fallback };
        let requests = self.complete_requests.then(tokio_util::task::TaskTracker::new);
        let options = RouterOptions { jwt, fallbacks, layers: self.layers, requests: requests.clone() };
        let router = build_router(router, options);
        tracing::info!(port, "Orionjs host listening");

        let (reason_tx, reason_rx) = tokio::sync::oneshot::channel();
        let shutdown = async move {
            let _ = reason_tx.send(wait_for_stop(exited).await);
        };
        let service = fallback::without_axum_allow(router);
        let service = axum::ServiceExt::<Request>::into_make_service_with_connect_info::<SocketAddr>(service);
        let served = axum::serve(listener, service)
            .with_graceful_shutdown(shutdown)
            .await;

        if let Some(requests) = requests {
            requests.close();
            requests.wait().await;
        }
        controllers.stop().await;
        if let Some(node) = node {
            node.stop().await;
        }
        served?;
        match reason_rx.await.ok().flatten() {
            Some(reason) => Err(StartError(reason)),
            None => Ok(()),
        }
    }
}

/// The jobs and echoes running in this host.
struct Controllers {
    jobs: Vec<JobsHandle>,
    echoes: Option<EchoesHandle>,
    echoes_router: Option<Router>,
}

impl Controllers {
    async fn start(
        jobs: Vec<Jobs>,
        echoes: Option<Echoes>,
        node: Option<&NodeClient>,
    ) -> Result<Self> {
        let (echoes_router, echoes) = match echoes {
            Some(echoes) => {
                let (router, handle) = echoes.start(node.cloned()).await?;
                (Some(router), Some(handle))
            }
            None => (None, None),
        };
        // The first pool also runs the app's jobs, except the ones the other pools run in Rust.
        let mut pools = jobs.into_iter();
        let mut handles = Vec::new();
        if let Some(first) = pools.next() {
            let others: Vec<Jobs> = pools.collect();
            let elsewhere = others.iter().flat_map(Jobs::job_names);
            handles.push(first.runs_elsewhere(elsewhere.collect::<Vec<_>>()).start(node.cloned()));
            handles.extend(others.into_iter().map(|jobs| jobs.start(None)));
        }
        Ok(Self { jobs: handles, echoes, echoes_router })
    }

    /// Stops taking work and waits for what is running. Node keeps running until then, so
    /// the jobs and echoes it executes can finish.
    async fn stop(self) {
        let jobs = async {
            let mut pools: tokio::task::JoinSet<()> = self.jobs.into_iter().map(JobsHandle::stop).collect();
            while pools.join_next().await.is_some() {}
        };
        let echoes = async {
            if let Some(echoes) = self.echoes {
                echoes.stop().await;
            }
        };
        tokio::join!(jobs, echoes);
    }
}

struct RouterOptions {
    jwt: Option<JwtConfig>,
    fallbacks: fallback::Fallbacks,
    layers: Vec<RouterLayer>,
    /// With [`App::complete_requests`], the running requests.
    requests: Option<tokio_util::task::TaskTracker>,
}

fn build_router(rust_routes: Router, options: RouterOptions) -> Router {
    let has_fallbacks = !options.fallbacks.is_empty();
    let mut router = fallback::with_fallback(rust_routes, options.fallbacks);
    for layer in options.layers {
        router = layer(router);
    }
    if has_fallbacks {
        router = fallback::mark_without_allow(router);
    }
    if let Some(requests) = options.requests {
        router = complete::layer(router, requests);
    }
    // Outside the app's layers, so they can read the JWT config and are traced. A 5xx is
    // logged by whatever answered it (like Node), so the trace only logs it at debug.
    let failure = DefaultOnFailure::new().level(tracing::Level::DEBUG);
    router = router.layer(TraceLayer::new_for_http().on_failure(failure));
    match options.jwt {
        Some(jwt) => router.layer(Extension(jwt)),
        None => router,
    }
}

/// `None` on SIGINT/SIGTERM, the reason when Orionjs exits by itself.
async fn wait_for_stop(
    exited: Option<tokio::sync::oneshot::Receiver<std::process::ExitStatus>>,
) -> Option<String> {
    let node_exited = async {
        match exited {
            Some(exited) => match exited.await {
                Ok(status) => format!("Orionjs exited with {status}"),
                Err(_) => std::future::pending().await,
            },
            None => std::future::pending().await,
        }
    };
    // Registered once serving, so a SIGTERM during startup still stops the host right away.
    let mut terminate =
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(terminate) => terminate,
            Err(error) => return Some(format!("Unable to listen to SIGTERM: {error}")),
        };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => None,
        _ = terminate.recv() => None,
        reason = node_exited => {
            tracing::error!(reason, "Stopping the host");
            Some(reason)
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::{HeaderValue, Request, StatusCode};
    use axum::middleware::{self, Next};
    use axum::response::Response;
    use axum::routing::get;
    use serde::Deserialize;
    use tower::ServiceExt as _;

    use super::{App, Jwt, JwtConfig, Router, RouterOptions, build_router};

    async fn tag(request: axum::extract::Request, next: Next) -> Response {
        let mut response = next.run(request).await;
        response.headers_mut().insert("x-layer", HeaderValue::from_static("yes"));
        response
    }

    #[derive(Deserialize)]
    struct Claims {
        sub: String,
    }

    /// A middleware that answers 401 for invalid tokens on every route, with the app's config.
    async fn check_token(request: axum::extract::Request, next: Next) -> Response {
        use axum::response::IntoResponse;
        let config = request.extensions().get::<JwtConfig>().cloned();
        match config.map(|config| config.verify::<Claims>(request.headers())) {
            Some(Err(error)) => error.into_response(),
            _ => next.run(request).await,
        }
    }

    #[tokio::test]
    async fn layers_wrap_routes_and_fallbacks() {
        let app = App::new()
            .routes(Router::new().route("/me", get(|claims: Option<Jwt<Claims>>| async move {
                claims.map_or_else(|| "anonymous".to_owned(), |Jwt(claims)| claims.sub)
            })))
            .layer(middleware::from_fn(check_token))
            .layer(middleware::from_fn(tag));
        let options = RouterOptions {
            jwt: Some(JwtConfig::hs256("secret").header("x-orion-jwt")),
            fallbacks: super::fallback::Fallbacks { node: None, handler: app.fallback },
            layers: app.layers,
            requests: None,
        };
        let router = build_router(app.router, options);
        let call = async |uri: &str, token: Option<&str>| {
            let mut request = Request::get(uri);
            if let Some(token) = token {
                request = request.header("x-orion-jwt", token);
            }
            let response = router.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
            let layered = response.headers().contains_key("x-layer");
            let status = response.status();
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            (status, layered, String::from_utf8(body.to_vec()).unwrap())
        };

        assert_eq!(call("/me", None).await, (StatusCode::OK, true, "anonymous".into()));
        let (status, layered, _) = call("/missing", None).await;
        assert_eq!((status, layered), (StatusCode::NOT_FOUND, true));
        let (status, layered, body) = call("/missing", Some("not-a-token")).await;
        assert_eq!((status, layered), (StatusCode::UNAUTHORIZED, true));
        assert!(body.contains("AuthError"));
    }

    /// A request dropped halfway (the client left) runs to the end only with `complete_requests`.
    #[tokio::test]
    async fn completes_requests_when_the_client_leaves() {
        for complete in [false, true] {
            let finished = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = finished.clone();
            let slow = get(move || {
                let flag = flag.clone();
                async move {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            });
            let requests = complete.then(tokio_util::task::TaskTracker::new);
            let options = RouterOptions {
                jwt: None,
                fallbacks: super::fallback::Fallbacks { node: None, handler: None },
                layers: Vec::new(),
                requests: requests.clone(),
            };
            let router = build_router(Router::new().route("/slow", slow), options);
            let request = Request::get("/slow").body(Body::empty()).unwrap();
            let call = router.oneshot(request);
            assert!(tokio::time::timeout(std::time::Duration::from_millis(10), call).await.is_err());
            if let Some(requests) = requests {
                requests.close();
                requests.wait().await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            assert_eq!(finished.load(std::sync::atomic::Ordering::SeqCst), complete);
        }
    }
}
