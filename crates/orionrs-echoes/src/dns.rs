//! A short cache in front of the system resolver of the echoes client. `getaddrinfo` blocks,
//! so each lookup takes a blocking thread: a burst of new connections to a service took one
//! per connection.

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use hyper_util::client::legacy::connect::dns::{GaiResolver, Name};
use tower::Service;

/// How long a lookup is reused. Short, so a service that moves is found again soon.
const TTL: Duration = Duration::from_secs(30);

type Lookups = Arc<Mutex<HashMap<String, (Instant, Vec<SocketAddr>)>>>;

/// Reuses the addresses of a host for [`TTL`].
#[derive(Clone)]
pub(crate) struct CachedResolver<R = GaiResolver> {
    inner: R,
    lookups: Lookups,
}

impl CachedResolver {
    pub(crate) fn new() -> Self {
        Self::with(GaiResolver::new())
    }
}

impl<R> CachedResolver<R> {
    fn with(inner: R) -> Self {
        Self { inner, lookups: Lookups::default() }
    }

    fn cached(&self, host: &str) -> Option<Vec<SocketAddr>> {
        let lookups = self.lookups.lock().unwrap_or_else(PoisonError::into_inner);
        let (at, addresses) = lookups.get(host)?;
        (at.elapsed() < TTL).then(|| addresses.clone())
    }
}

impl<R, A> Service<Name> for CachedResolver<R>
where
    R: Service<Name, Response = A, Error = std::io::Error> + Clone + Send + 'static,
    R::Future: Send,
    A: Iterator<Item = SocketAddr>,
{
    type Response = std::vec::IntoIter<SocketAddr>;
    type Error = std::io::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _context: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, name: Name) -> Self::Future {
        let host = name.as_str().to_string();
        if let Some(addresses) = self.cached(&host) {
            return Box::pin(std::future::ready(Ok(addresses.into_iter())));
        }
        let mut inner = self.inner.clone();
        let lookups = self.lookups.clone();
        Box::pin(async move {
            std::future::poll_fn(|context| inner.poll_ready(context)).await?;
            let addresses: Vec<SocketAddr> = inner.call(name).await?.collect();
            let mut lookups = lookups.lock().unwrap_or_else(PoisonError::into_inner);
            lookups.retain(|_, (at, _)| at.elapsed() < TTL);
            lookups.insert(host, (Instant::now(), addresses.clone()));
            Ok(addresses.into_iter())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::str::FromStr;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll};

    use hyper_util::client::legacy::connect::dns::Name;
    use tower::{Service, ServiceExt};

    use super::CachedResolver;

    /// Counts lookups.
    #[derive(Clone, Default)]
    struct Counting(Arc<AtomicUsize>);

    impl Service<Name> for Counting {
        type Response = std::vec::IntoIter<SocketAddr>;
        type Error = std::io::Error;
        type Future = std::future::Ready<Result<Self::Response, Self::Error>>;

        fn poll_ready(&mut self, _context: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            Poll::Ready(Ok(()))
        }

        fn call(&mut self, _name: Name) -> Self::Future {
            self.0.fetch_add(1, Ordering::SeqCst);
            std::future::ready(Ok(vec![SocketAddr::from(([10, 0, 0, 1], 0))].into_iter()))
        }
    }

    #[tokio::test]
    async fn looks_up_each_host_once_while_fresh() {
        let lookups = Counting::default();
        let resolver = CachedResolver::with(lookups.clone());
        for _ in 0..3 {
            let addresses: Vec<_> = resolver.clone().oneshot(Name::from_str("tabs").unwrap()).await.unwrap().collect();
            assert_eq!(addresses, [SocketAddr::from(([10, 0, 0, 1], 0))]);
        }
        resolver.clone().oneshot(Name::from_str("users").unwrap()).await.unwrap();
        assert_eq!(lookups.0.load(Ordering::SeqCst), 2);
    }
}
