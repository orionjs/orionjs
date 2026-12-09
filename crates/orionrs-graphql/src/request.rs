//! Reads GraphQL requests the way Apollo Server 4 does in `@orion-js/graphql`.

use std::any::Any;
use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{FromRequest, Query, Request};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use serde_json::{Map, Value};

use crate::options::{ErrorFormat, GraphQLOptions};
use crate::response::bad_request;

const CSRF_MESSAGE: &str = "This operation has been blocked as a potential Cross-Site Request Forgery (CSRF). Please either specify a 'content-type' header (with a type that is not one of application/x-www-form-urlencoded, multipart/form-data, text/plain) or provide a non-empty value for one of the following headers: x-apollo-operation-name, apollo-require-preflight\n";

/// A GraphQL request from `POST` (a JSON body) or `GET` (query parameters), answered with an
/// Apollo error when Apollo would refuse it: requests a browser can send without a preflight
/// (CSRF prevention), batches, and bodies that aren't a GraphQL operation.
///
/// The body can be as large as axum allows: 2 MB, or what the route sets with
/// `.layer(axum::extract::DefaultBodyLimit::max(bytes))` (`bodyParserOptions.limit` in JS).
/// A larger one answers `413`.
///
/// Add the request's data (the viewer, for example) with [`GraphQLRequest::data`] and run it
/// with [`crate::execute`]. [`GraphQLOptions`], set on the route, turn off the CSRF prevention
/// and choose how errors are answered.
#[derive(Debug)]
pub struct GraphQLRequest {
    pub(crate) request: async_graphql::Request,
    pub(crate) is_get: bool,
    pub(crate) error_format: ErrorFormat,
}

impl GraphQLRequest {
    /// Data for the resolvers, read with `context.data::<D>()`.
    pub fn data<D: Any + Send + Sync>(mut self, data: D) -> Self {
        self.request = self.request.data(data);
        self
    }
}

impl<S: Send + Sync> FromRequest<S> for GraphQLRequest {
    type Rejection = Response;

    async fn from_request(request: Request, _state: &S) -> Result<Self, Response> {
        let (read, options) = read(request).await?;
        match read {
            Read::Get(request) => Ok(Self { request: *request, is_get: true, error_format: options.error_format }),
            Read::Post(Value::Array(_)) => Err(bad_request(StatusCode::BAD_REQUEST, "Operation batching disabled.")),
            Read::Post(body) => from_post(body, &options),
        }
    }
}

const MISSING_BODY: &str = "POST body missing, invalid Content-Type, or JSON object has no keys.";

fn from_post(body: Value, options: &GraphQLOptions) -> Result<GraphQLRequest, Response> {
    match body {
        Value::Object(body) if !body.is_empty() => from_body(&body)
            .map(|request| GraphQLRequest { request, is_get: false, error_format: options.error_format }),
        _ => Err(bad_request(StatusCode::BAD_REQUEST, MISSING_BODY)),
    }
}

/// A request read up to its operation: the `GET` parameters or the `POST` JSON body.
enum Read {
    Get(Box<async_graphql::Request>),
    Post(Value),
}

/// The request read up to its operation, and the route's [`GraphQLOptions`].
async fn read(request: Request) -> Result<(Read, GraphQLOptions), Response> {
    let options = request.extensions().get::<GraphQLOptions>().cloned().unwrap_or_default();
    if options.csrf_prevention && !is_preflighted(request.headers()) {
        return Err(bad_request(StatusCode::BAD_REQUEST, CSRF_MESSAGE));
    }
    if request.method() == Method::GET {
        let Query(params) = Query::<Vec<(String, String)>>::try_from_uri(request.uri())
            .map_err(|_| bad_request(StatusCode::BAD_REQUEST, "Invalid query string"))?;
        return from_search_params(&params).map(|request| (Read::Get(Box::new(request)), options));
    }
    if request.method() != Method::POST {
        let mut response =
            bad_request(StatusCode::METHOD_NOT_ALLOWED, "Apollo Server supports only GET/POST requests.");
        response.headers_mut().insert(header::ALLOW, HeaderValue::from_static("GET, POST"));
        return Err(response);
    }
    if !is_json(request.headers()) {
        return Err(bad_request(StatusCode::BAD_REQUEST, MISSING_BODY));
    }
    // Up to axum's body limit: 2 MB, or the route's `DefaultBodyLimit`.
    let bytes = Bytes::from_request(request, &()).await.map_err(|rejection| {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            bad_request(StatusCode::PAYLOAD_TOO_LARGE, "request entity too large")
        } else {
            // The client went away or sent a broken body: not a size problem.
            bad_request(StatusCode::BAD_REQUEST, "Unable to read the request body")
        }
    })?;
    serde_json::from_slice::<Value>(&bytes)
        .map(|body| (Read::Post(body), options))
        .map_err(|_| bad_request(StatusCode::BAD_REQUEST, "POST body sent invalid JSON."))
}

/// A [`GraphQLRequest`] that may also be a batch: a `POST` body with an array of operations,
/// what Apollo Client sends with `BatchHttpLink` (`batch: true`). Apollo Server 4 refuses
/// batches, like [`GraphQLRequest`]; use this for clients of an older server that send them.
/// Limit their size with [`GraphQLOptions::max_batch_size`]. Run it with
/// [`crate::execute_batch`].
#[derive(Debug)]
pub struct GraphQLBatchRequest {
    pub(crate) requests: Vec<GraphQLRequest>,
    /// Sent as an array, so answered as one.
    pub(crate) is_batch: bool,
}

impl GraphQLBatchRequest {
    /// Data for the resolvers of each operation, read with `context.data::<D>()`.
    #[must_use]
    pub fn data<D: Any + Clone + Send + Sync>(mut self, data: D) -> Self {
        self.requests = self.requests.into_iter().map(|request| request.data(data.clone())).collect();
        self
    }
}

impl<S: Send + Sync> FromRequest<S> for GraphQLBatchRequest {
    type Rejection = Response;

    async fn from_request(request: Request, _state: &S) -> Result<Self, Response> {
        let (read, options) = read(request).await?;
        match read {
            Read::Get(request) => {
                let request = GraphQLRequest { request: *request, is_get: true, error_format: options.error_format };
                Ok(Self { requests: vec![request], is_batch: false })
            }
            Read::Post(Value::Array(operations)) if !operations.is_empty() => {
                if let Some(max) = options.max_batch_size.filter(|max| operations.len() > *max) {
                    let received = operations.len();
                    let message = format!("Batch requests are limited to {max} operations. Received {received}.");
                    return Err(bad_request(StatusCode::BAD_REQUEST, &message));
                }
                let requests = operations.into_iter().map(|body| from_post(body, &options)).collect::<Result<_, _>>()?;
                Ok(Self { requests, is_batch: true })
            }
            Read::Post(body) => {
                from_post(body, &options).map(|request| Self { requests: vec![request], is_batch: false })
            }
        }
    }
}

fn from_body(body: &Map<String, Value>) -> Result<async_graphql::Request, Response> {
    let query = match body.get("query") {
        None | Some(Value::Null) => None,
        Some(Value::String(query)) => Some(query.clone()),
        Some(_) => return Err(bad_request(StatusCode::BAD_REQUEST, "GraphQL queries must be strings.")),
    };
    let operation_name = match body.get("operationName") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(name.clone()),
        Some(_) => {
            return Err(bad_request(StatusCode::BAD_REQUEST, "`operationName` in a POST body must be a string if provided."));
        }
    };
    let variables = match body.get("variables") {
        None | Some(Value::Null) => None,
        Some(Value::Object(variables)) => Some(variables.clone()),
        Some(_) => {
            return Err(bad_request(StatusCode::BAD_REQUEST, "`variables` in a POST body should be provided as an object."));
        }
    };
    build(query, operation_name, variables)
}

fn from_search_params(pairs: &[(String, String)]) -> Result<async_graphql::Request, Response> {
    let mut params = HashMap::new();
    for (key, value) in pairs {
        if params.insert(key.as_str(), value.as_str()).is_some()
            && ["query", "variables", "operationName", "extensions"].contains(&key.as_str())
        {
            let message = format!("The '{key}' search parameter may only be specified once.");
            return Err(bad_request(StatusCode::BAD_REQUEST, &message));
        }
    }
    let variables = match params.get("variables") {
        None => None,
        Some(variables) => match serde_json::from_str::<Value>(variables) {
            Ok(Value::Object(variables)) => Some(variables),
            Ok(Value::Null) => None,
            _ => return Err(bad_request(StatusCode::BAD_REQUEST, "The variables search parameter contains invalid JSON.")),
        },
    };
    let text = |name: &str| params.get(name).map(|value| (*value).to_string());
    build(text("query"), text("operationName"), variables)
}

fn build(
    query: Option<String>,
    operation_name: Option<String>,
    variables: Option<Map<String, Value>>,
) -> Result<async_graphql::Request, Response> {
    let Some(query) = query.filter(|query| !query.is_empty()) else {
        return Err(bad_request(
            StatusCode::BAD_REQUEST,
            "GraphQL operations must contain a non-empty `query` or a `persistedQuery` extension.",
        ));
    };
    let mut request = async_graphql::Request::new(query);
    if let Some(name) = operation_name {
        request = request.operation_name(name);
    }
    if let Some(variables) = variables {
        request = request.variables(async_graphql::Variables::from_json(Value::Object(variables)));
    }
    Ok(request)
}

/// Apollo's CSRF prevention: a request must have a content type a browser can't send without a
/// preflight, or one of Apollo's headers.
fn is_preflighted(headers: &HeaderMap) -> bool {
    let has_header = |name: &str| headers.get(name).is_some_and(|value| !value.is_empty());
    if has_header("x-apollo-operation-name") || has_header("apollo-require-preflight") {
        return true;
    }
    content_type(headers).is_some_and(|essence| {
        !["application/x-www-form-urlencoded", "multipart/form-data", "text/plain"].contains(&essence.as_str())
    })
}

fn is_json(headers: &HeaderMap) -> bool {
    content_type(headers).is_some_and(|essence| essence == "application/json" || essence.ends_with("+json"))
}

/// The media type, without parameters.
fn content_type(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::CONTENT_TYPE)?.to_str().ok()?;
    Some(value.split(';').next().unwrap_or_default().trim().to_ascii_lowercase())
}
