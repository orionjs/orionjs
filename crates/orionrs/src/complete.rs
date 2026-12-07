//! Requests that finish even when the client leaves, like in Node ([`crate::App::complete_requests`]).

use axum::Router;
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tokio_util::task::TaskTracker;

/// Runs each request in its own task and waits for it, so dropping the request (the client
/// closed the connection, a load balancer or a caller timed out) doesn't cancel its handler
/// between two writes. `tracker` lets the host wait for them on shutdown.
pub(crate) fn layer(router: Router, tracker: TaskTracker) -> Router {
    router.layer(axum::middleware::from_fn_with_state(tracker, complete))
}

async fn complete(State(tracker): State<TaskTracker>, request: Request, next: Next) -> Response {
    match tracker.spawn(next.run(request)).await {
        Ok(response) => response,
        Err(error) => {
            tracing::error!(%error, "A request handler panicked");
            orionrs_core::Error::internal("The request handler panicked").into_response()
        }
    }
}
