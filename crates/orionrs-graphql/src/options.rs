//! How [`crate::GraphQLRequest`] reads requests and [`crate::execute`] answers them, for
//! clients of an older Orionjs server.

/// How requests are read and answered, set on the route with an `Extension` layer. Without it,
/// requests are read and answered like `@orion-js/graphql` 4 (Apollo Server 4).
///
/// For the clients of an Orionjs 2 or 3 app (Apollo Server 3):
///
/// ```no_run
/// # async fn graphql(request: orionrs_graphql::GraphQLBatchRequest) {}
/// use orionrs::prelude::*;
/// use orionrs_graphql::{ErrorFormat, GraphQLOptions};
///
/// let options = GraphQLOptions::new()
///     .error_format(ErrorFormat::OrionV2)
///     .csrf_prevention(false)
///     .max_batch_size(25);
/// let routes: Router = Router::new().route("/graphql", get(graphql).post(graphql)).layer(axum::Extension(options));
/// ```
#[derive(Debug, Clone)]
pub struct GraphQLOptions {
    pub(crate) error_format: ErrorFormat,
    pub(crate) csrf_prevention: bool,
    pub(crate) max_batch_size: Option<usize>,
}

impl Default for GraphQLOptions {
    fn default() -> Self {
        Self { error_format: ErrorFormat::OrionV4, csrf_prevention: true, max_batch_size: None }
    }
}

impl GraphQLOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// How errors reach the client. Default [`ErrorFormat::OrionV4`].
    #[must_use]
    pub fn error_format(mut self, error_format: ErrorFormat) -> Self {
        self.error_format = error_format;
        self
    }

    /// Apollo Server 4's CSRF prevention: refuses requests a browser can send without a
    /// preflight unless they have an `x-apollo-operation-name` or `apollo-require-preflight`
    /// header. On by default; Apollo Server 3 and its clients don't have it.
    #[must_use]
    pub fn csrf_prevention(mut self, enabled: bool) -> Self {
        self.csrf_prevention = enabled;
        self
    }

    /// The most operations a [`crate::GraphQLBatchRequest`] runs; a larger batch is refused
    /// with a 400. Unlimited by default. Limit it so that a batch can't get around rate limits,
    /// such as the attempts of a code verification.
    #[must_use]
    pub fn max_batch_size(mut self, max_batch_size: usize) -> Self {
        self.max_batch_size = Some(max_batch_size);
        self
    }
}

/// How errors reach the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ErrorFormat {
    /// `@orion-js/graphql` 4: an Orionjs error has the message and `extensions` (`code`,
    /// `info`...), like any GraphQL error. A request with variables that can't be read is
    /// answered `200`.
    #[default]
    OrionV4,
    /// `@orion-js/graphql` 2 and 3 (`formatError`): an Orionjs error is its `getInfo()` alone,
    /// `{error, message, extra}` for a `UserError` and `{error: 'validationError', message,
    /// validationErrors}` for a `ValidationError`, without `path`, `locations` or `extensions`.
    /// Any other resolver error is `{error: 'INTERNAL_SERVER_ERROR', message: 'Internal server
    /// error', extra: {hash}}`. GraphQL errors (parse, validation, variables) keep Apollo's
    /// shape, and, like Apollo Server 3, any operation that doesn't run is answered `400`.
    OrionV2,
}
