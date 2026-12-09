//! The app stopping, for connections that outlive their request.

use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tokio_util::task::task_tracker::TaskTrackerToken;

/// Tells the connections that outlive their request, like WebSocket connections, that the app is
/// stopping, and lets the app wait for them to close. The HTTP server drains requests on
/// shutdown, but stops tracking a connection once it upgrades to a WebSocket.
///
/// `orionrs::App` adds it to every request; read it with
/// `request.extensions().get::<Shutdown>()`, hold a [`Shutdown::connection`] while the
/// connection is open, and close it once [`Shutdown::stopping`] resolves. The app waits for
/// those connections before it stops, so close them promptly.
#[derive(Debug, Clone, Default)]
pub struct Shutdown {
    stopping: CancellationToken,
    connections: TaskTracker,
}

/// An open connection: the app waits for it to drop before it stops.
#[derive(Debug)]
pub struct Connection(#[expect(dead_code, reason = "held until the connection closes")] TaskTrackerToken);

impl Shutdown {
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolves once the app starts stopping (right away if it already did).
    pub async fn stopping(&self) {
        self.stopping.cancelled().await;
    }

    pub fn is_stopping(&self) -> bool {
        self.stopping.is_cancelled()
    }

    /// Hold it while the connection is open.
    pub fn connection(&self) -> Connection {
        Connection(self.connections.token())
    }

    /// Starts stopping: [`Shutdown::stopping`] resolves.
    pub fn stop(&self) {
        self.stopping.cancel();
        self.connections.close();
    }

    /// Once stopping, resolves when every [`Connection`] dropped.
    pub async fn closed(&self) {
        self.connections.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::Shutdown;

    #[tokio::test]
    async fn waits_for_connections_once_stopping() {
        let shutdown = Shutdown::new();
        let connection = shutdown.connection();
        assert!(!shutdown.is_stopping());
        shutdown.stop();
        shutdown.stopping().await;
        let closed = shutdown.closed();
        tokio::pin!(closed);
        assert!(futures_poll(&mut closed).is_none(), "a connection is open");
        drop(connection);
        closed.await;
    }

    fn futures_poll<F: Future + Unpin>(future: &mut F) -> Option<F::Output> {
        let waker = std::task::Waker::noop();
        match std::pin::Pin::new(future).poll(&mut std::task::Context::from_waker(waker)) {
            std::task::Poll::Ready(output) => Some(output),
            std::task::Poll::Pending => None,
        }
    }
}
