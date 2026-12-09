//! Runs a request and answers it like Apollo Server 4 in `@orion-js/graphql`.

use async_graphql::parser::types::{ExecutableDocument, OperationType, Selection, SelectionSet};
use async_graphql::parser::{Pos, parse_query};
use async_graphql::{Executor, ServerError, Variables};
use async_graphql_value::Value as InputValue;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use orionrs_core::json_response;
use serde_json::{Map, Value, json};

use crate::GraphQLRequest;
use crate::errors::{format_resolver_error, orion_v2_error};
use crate::extension::get_operation;
use crate::options::ErrorFormat;

/// An Apollo error answered before running the operation.
pub(crate) fn bad_request(status: StatusCode, message: &str) -> Response {
    json_response(status, &json!({"errors": [{"message": message, "extensions": {"code": "BAD_REQUEST"}}]}))
}

/// Runs the request with `executor`, a schema built with [`crate::schema`], and answers like
/// Apollo Server:
///
/// - 400 `GRAPHQL_PARSE_FAILED` for a query that doesn't parse and `GRAPHQL_VALIDATION_FAILED`
///   for one that doesn't validate;
/// - 200 `BAD_USER_INPUT` for missing variables or variables of the wrong type;
/// - 405 for a mutation sent with `GET`;
/// - otherwise 200 with the data and the resolvers' errors. A failed field is `null`, or the
///   closest nullable field above it is, as in graphql-js.
///
/// Resolver errors get the message and `extensions` of `@orion-js/graphql`: an orionrs
/// `Error::User`, `Error::Validation` or `Error::Auth` returned with `?` reaches the client like
/// the JS `UserError` and `ValidationError` (`isOrionError`, `isValidationError`, `code`,
/// `hash` and `info`). Any other error returned with `?` (`Error::Internal`, a MongoDB error...)
/// is logged and reaches the client as `Internal server error` with its hash.
/// `async_graphql::Error::new(message)` is sent as it is. With [`ErrorFormat::OrionV2`]
/// (set in [`crate::GraphQLOptions`]), errors are answered like Orionjs 2 and 3 instead.
pub async fn execute<E: Executor>(executor: &E, request: GraphQLRequest) -> Response {
    let GraphQLRequest { request, is_get, error_format } = request;
    // The schema parses the query too; it is parsed here only to refuse a mutation sent with
    // `GET`, and to classify errors: not for a `POST` that runs without them (most requests).
    let parse = |query: &str| {
        parse_query(query).map_err(|error| {
            let error = ServerError::from(error);
            operation_errors(StatusCode::BAD_REQUEST, vec![error], "GRAPHQL_PARSE_FAILED")
        })
    };
    let mut document = None;
    if is_get {
        let parsed = match parse(&request.query) {
            Ok(parsed) => parsed,
            Err(response) => return response,
        };
        let operation = get_operation(&parsed, request.operation_name.as_deref());
        if operation.is_some_and(|operation| operation.ty == OperationType::Mutation) {
            let message = "Can only perform a mutation operation from a POST request.";
            let mut response = bad_request(StatusCode::METHOD_NOT_ALLOWED, message);
            response.headers_mut().insert(header::ALLOW, HeaderValue::from_static("POST"));
            return response;
        }
        document = Some(parsed);
    }
    // Kept to parse it if the response has errors (a `GET` one is already parsed).
    let query = if is_get { String::new() } else { request.query.clone() };
    let variables = request.variables.clone();
    let response = executor.execute(request).await;
    if response.errors.is_empty() {
        return answer(response, error_format);
    }
    let document = match document.map_or_else(|| parse(&query), Ok) {
        Ok(document) => document,
        Err(response) => return response,
    };
    let kinds: Vec<ErrorKind> = response.errors.iter().map(|error| classify(error, &document)).collect();
    if !kinds.is_empty() && !kinds.contains(&ErrorKind::Execution) {
        let errors = response.errors.into_iter().map(|error| describe_variable_error(error, &document, &variables));
        return request_errors(errors.collect(), &kinds, error_format);
    }
    answer(response, error_format)
}

/// The `200` answer: the data, and the resolvers' errors as `@orion-js/graphql` sends them.
fn answer(mut response: async_graphql::Response, error_format: ErrorFormat) -> Response {
    let errors: Vec<Value> = response
        .errors
        .iter_mut()
        .map(|error| {
            if error_format == ErrorFormat::OrionV2
                && let Some(error) = orion_v2_error(error)
            {
                return error;
            }
            format_resolver_error(error);
            serde_json::to_value(&*error).unwrap_or_default()
        })
        .collect();
    let mut body = Map::new();
    if !errors.is_empty() {
        body.insert("errors".into(), Value::Array(errors));
    }
    let mut data = response.data.into_json().unwrap_or_default();
    write_numbers_like_js(&mut data);
    body.insert("data".into(), data);
    json_response(StatusCode::OK, &body)
}

/// Runs a [`crate::GraphQLBatchRequest`]: a single operation like [`execute`], and a batch
/// with each operation run at the same time and answered like [`execute`] would, in an array
/// (`200`), like the batches of Apollo Server 3.
pub async fn execute_batch<E: Executor>(executor: &E, request: crate::GraphQLBatchRequest) -> Response {
    let crate::GraphQLBatchRequest { mut requests, is_batch } = request;
    if !is_batch && let Some(request) = requests.pop() {
        return execute(executor, request).await;
    }
    let responses = futures_util::future::join_all(requests.into_iter().map(|request| execute(executor, request))).await;
    let mut bodies = Vec::with_capacity(responses.len());
    for response in responses {
        let bytes = http_body_util::BodyExt::collect(response.into_body()).await.map(http_body_util::Collected::to_bytes).unwrap_or_default();
        bodies.push(serde_json::from_slice::<Value>(&bytes).unwrap_or_default());
    }
    json_response(StatusCode::OK, &Value::Array(bodies))
}

/// `JSON.stringify` writes a `Float` that is an integer without a fraction (`1`, not `1.0`).
fn write_numbers_like_js(value: &mut Value) {
    match value {
        Value::Number(number) if number.is_f64() => {
            let float = number.as_f64().unwrap_or_default();
            if float.fract() != 0.0 || float.abs() >= 9_007_199_254_740_992.0 {
                return;
            }
            #[expect(clippy::cast_possible_truncation, reason = "an integer within ±2^53, so exact in i64")]
            let integer = float as i64;
            *number = integer.into();
        }
        Value::Array(items) => items.iter_mut().for_each(write_numbers_like_js),
        Value::Object(fields) => fields.values_mut().for_each(write_numbers_like_js),
        _ => {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ErrorKind {
    /// A resolver failed.
    Execution,
    /// A variable is missing or has the wrong type: Apollo answers 200 `BAD_USER_INPUT`.
    BadInput,
    /// The operation can't run: 400.
    Invalid(&'static str),
}

/// `async-graphql` reports some errors that stop an operation before it runs in Apollo while
/// running it (a scalar that doesn't parse), and argument errors the same way whether the value
/// was written in the query or came in a variable. Errors with a source come from resolvers.
fn classify(error: &ServerError, document: &ExecutableDocument) -> ErrorKind {
    if error.source.is_some() {
        return ErrorKind::Execution;
    }
    let message = error.message.as_str();
    let is_missing_variable = message.starts_with("Variable \"$")
        && (message.ends_with(" was not provided.") || message.ends_with(" must not be null."));
    if is_missing_variable || (message.starts_with("Variable ") && message.ends_with(" is not defined.")) {
        return ErrorKind::BadInput;
    }
    let argument = match message.strip_prefix("Invalid value for argument \"") {
        Some(argument) => Some(argument.split('"').next().unwrap_or_default()),
        None if message.starts_with("Failed to parse ") => Some(""),
        None => None,
    };
    if let Some(argument) = argument {
        if is_variable_input(document, &error.locations, argument) {
            return ErrorKind::BadInput;
        }
        return ErrorKind::Invalid("GRAPHQL_VALIDATION_FAILED");
    }
    if !error.path.is_empty() {
        return ErrorKind::Execution;
    }
    if message.starts_with("Operation name required") || message.starts_with("Unknown operation named") {
        return ErrorKind::Invalid("OPERATION_RESOLUTION_FAILURE");
    }
    ErrorKind::Invalid("GRAPHQL_VALIDATION_FAILED")
}

/// The answer to an operation that didn't run.
/// graphql-js' message for a variable a scalar can't parse, at the variable's definition:
/// `Variable "$date" got invalid value "x"; DateTime cannot represent…`. `async-graphql` says
/// `Failed to parse "Date": …` where the variable is used.
fn describe_variable_error(error: ServerError, document: &ExecutableDocument, variables: &Variables) -> ServerError {
    let Some(reason) = error.message.strip_prefix("Failed to parse ").and_then(|rest| rest.split_once("\": ")) else {
        return error;
    };
    let mut sets: Vec<&SelectionSet> =
        document.operations.iter().map(|(_, operation)| &operation.node.selection_set.node).collect();
    sets.extend(document.fragments.values().map(|fragment| &fragment.node.selection_set.node));
    let name = error.locations.iter().find_map(|location| {
        sets.iter().find_map(|set| match find_argument(set, *location, None)? {
            InputValue::Variable(name) => Some(name.clone()),
            _ => None,
        })
    });
    let Some(name) = name else { return error };
    let definition = document
        .operations
        .iter()
        .find_map(|(_, operation)| operation.node.variable_definitions.iter().find(|definition| definition.node.name.node == name));
    let Some(definition) = definition else { return error };
    let value = variables.get(&name).cloned().and_then(|value| value.into_json().ok()).unwrap_or_default();
    let message = format!("Variable \"${name}\" got invalid value {value}; {}", reason.1);
    ServerError::new(message, Some(definition.pos))
}

fn request_errors(errors: Vec<ServerError>, kinds: &[ErrorKind], error_format: ErrorFormat) -> Response {
    // An invalid document is answered as such even when a variable is wrong too.
    if kinds.iter().all(|kind| *kind == ErrorKind::BadInput) {
        // Apollo Server 3 answers 400 to any operation that didn't run.
        let status = if error_format == ErrorFormat::OrionV2 { StatusCode::BAD_REQUEST } else { StatusCode::OK };
        return operation_errors(status, errors, "BAD_USER_INPUT");
    }
    let code = kinds
        .iter()
        .find_map(|kind| match kind {
            ErrorKind::Invalid(code) => Some(*code),
            _ => None,
        })
        .unwrap_or("GRAPHQL_VALIDATION_FAILED");
    // Apollo checks variables only once the document is valid.
    let errors = errors.into_iter().zip(kinds).filter(|(_, kind)| **kind != ErrorKind::BadInput).map(|(error, _)| error);
    operation_errors(StatusCode::BAD_REQUEST, errors.collect(), code)
}

fn operation_errors(status: StatusCode, errors: Vec<ServerError>, code: &str) -> Response {
    let errors: Vec<Value> = errors
        .into_iter()
        .map(|error| {
            let mut value = json!({"message": error.message});
            if !error.locations.is_empty() {
                value["locations"] = serde_json::to_value(&error.locations).unwrap_or_default();
            }
            value["extensions"] = json!({"code": code});
            value
        })
        .collect();
    json_response(status, &json!({"errors": errors}))
}

/// Whether the invalid input came in a variable: the value at `path` (`input.values.1`, from the
/// argument at one of `locations`) is a variable or inside one. Without a path, whether the
/// argument at the location has a variable.
fn is_variable_input(document: &ExecutableDocument, locations: &[Pos], path: &str) -> bool {
    let mut sets: Vec<&SelectionSet> =
        document.operations.iter().map(|(_, operation)| &operation.node.selection_set.node).collect();
    sets.extend(document.fragments.values().map(|fragment| &fragment.node.selection_set.node));
    let mut segments = path.split('.').filter(|segment| !segment.is_empty());
    let argument = segments.next();
    let segments: Vec<&str> = segments.collect();
    locations.iter().any(|location| {
        sets.iter().filter_map(|set| find_argument(set, *location, argument)).any(|value| match argument {
            Some(_) => value_at(value, &segments).is_none_or(|value| matches!(value, InputValue::Variable(_))),
            None => has_variable(value),
        })
    })
}

/// The value of the argument at `location` (named `name`, when given).
fn find_argument<'a>(set: &'a SelectionSet, location: Pos, name: Option<&str>) -> Option<&'a InputValue> {
    set.items.iter().find_map(|selection| match &selection.node {
        Selection::Field(field) => field
            .node
            .arguments
            .iter()
            .find(|(argument, value)| {
                (argument.pos == location || value.pos == location)
                    && name.is_none_or(|name| argument.node.as_str() == name)
            })
            .map(|(_, value)| &value.node)
            .or_else(|| find_argument(&field.node.selection_set.node, location, name)),
        Selection::InlineFragment(fragment) => find_argument(&fragment.node.selection_set.node, location, name),
        Selection::FragmentSpread(_) => None,
    })
}

/// The value at `segments` inside `value`. `None` when a variable is on the way (the rest is
/// inside the variable's value).
fn value_at<'a>(value: &'a InputValue, segments: &[&str]) -> Option<&'a InputValue> {
    let Some((first, rest)) = segments.split_first() else { return Some(value) };
    let child = match value {
        InputValue::Variable(_) => return None,
        InputValue::List(items) => items.get(first.parse::<usize>().ok()?)?,
        InputValue::Object(fields) => fields.get(*first)?,
        _ => return Some(value),
    };
    value_at(child, rest)
}

/// A variable, or a list or input object with one.
fn has_variable(value: &InputValue) -> bool {
    match value {
        InputValue::Variable(_) => true,
        InputValue::List(items) => items.iter().any(has_variable),
        InputValue::Object(fields) => fields.values().any(has_variable),
        _ => false,
    }
}
