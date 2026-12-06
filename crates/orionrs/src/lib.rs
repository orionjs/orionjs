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

use std::net::SocketAddr;
use std::sync::OnceLock;

use axum::extract::Request;
use axum::{Extension, Router};
use tower_http::trace::TraceLayer;

pub use auth::{Jwt, JwtConfig};
pub use orionrs_core::node::Node;
pub use orionrs_core::{Error, Result, ResultExt, extract};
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
    pub use crate::mongo::{Id, IdPrefix};
    pub use crate::{App, Error, Jwt, JwtConfig, Node, Result, ResultExt, env};
    pub use crate::extract::{Json, Path, Query};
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

#[derive(Default)]
pub struct App {
    router: Router,
    node: Option<Node>,
    jwt: Option<JwtConfig>,
    jobs: Option<Jobs>,
    echoes: Option<Echoes>,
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
    pub fn jobs(mut self, jobs: Jobs) -> Self {
        self.jobs = Some(jobs);
        self
    }

    /// Echoes handled by this host. Event echoes the Orionjs app defines and these don't are
    /// consumed here too and delivered to Node; other requests are forwarded to Node.
    pub fn echoes(mut self, echoes: Echoes) -> Self {
        self.echoes = Some(echoes);
        self
    }

    /// Serves on `http_port` / `PORT` (default 3000) until SIGINT or SIGTERM. Then it drains
    /// requests, waits for running jobs and echoes, and stops Orionjs. Returns an error if
    /// Orionjs exits by itself.
    pub async fn run(self) -> Result<(), StartError> {
        init_tracing();
        let port = env()
            .get("http_port", "PORT")
            .and_then(|port| port.parse::<u16>().ok())
            .unwrap_or(3000);
        let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;

        let mut services = Vec::new();
        if self.jobs.is_some() {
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
        let router = build_router(router, jwt, client);
        tracing::info!(port, "Orionjs host listening");

        let (reason_tx, reason_rx) = tokio::sync::oneshot::channel();
        let shutdown = async move {
            let _ = reason_tx.send(wait_for_stop(exited).await);
        };
        let served = axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
            .with_graceful_shutdown(shutdown)
            .await;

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
    jobs: Option<JobsHandle>,
    echoes: Option<EchoesHandle>,
    echoes_router: Option<Router>,
}

impl Controllers {
    async fn start(
        jobs: Option<Jobs>,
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
        let jobs = jobs.map(|jobs| jobs.start(node.cloned()));
        Ok(Self { jobs, echoes, echoes_router })
    }

    /// Stops taking work and waits for what is running. Node keeps running until then, so
    /// the jobs and echoes it executes can finish.
    async fn stop(self) {
        let jobs = async {
            if let Some(jobs) = self.jobs {
                jobs.stop().await;
            }
        };
        let echoes = async {
            if let Some(echoes) = self.echoes {
                echoes.stop().await;
            }
        };
        tokio::join!(jobs, echoes);
    }
}

fn build_router(router: Router, jwt: Option<JwtConfig>, node: Option<NodeClient>) -> Router {
    let router = match node {
        Some(node) => {
            let forward = move |request: Request| async move { node.forward(request).await };
            // Also when a Rust route has the path but not the method, so `POST /items` still
            // reaches Node after `GET /items` moves to Rust.
            router.method_not_allowed_fallback(forward.clone()).fallback(forward)
        }
        None => router,
    };
    let router = router.layer(TraceLayer::new_for_http());
    match jwt {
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

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}
