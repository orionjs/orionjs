//! Runs a request and answers it like Apollo Server 4 in `@orion-js/graphql`.

use async_graphql::parser::types::{
    DocumentOperations, ExecutableDocument, OperationDefinition, OperationType, Selection, SelectionSet,
};
use async_graphql::parser::{Pos, parse_query};
use async_graphql::{ObjectType, Schema, ServerError, SubscriptionType, Variables};
use async_graphql_value::Value as InputValue;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use orionrs_core::json_response;
use serde_json::{Map, Value, json};

use crate::GraphQLRequest;
use crate::errors::format_resolver_error;
use crate::nulls::{Types, set_nulls};

/// An Apollo error answered before running the operation.
pub(crate) fn bad_request(status: StatusCode, message: &str) -> Response {
    json_response(status, &json!({"errors": [{"message": message, "extensions": {"code": "BAD_REQUEST"}}]}))
}

/// Runs the request with `schema` and answers like Apollo Server:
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
/// `async_graphql::Error::new(message)` is sent as it is.
pub async fn execute<Query, Mutation, Subscription>(
    schema: &Schema<Query, Mutation, Subscription>,
    request: GraphQLRequest,
) -> Response
where
    Query: ObjectType + 'static,
    Mutation: ObjectType + 'static,
    Subscription: SubscriptionType + 'static,
{
    let GraphQLRequest { request, is_get } = request;
    let document = match parse_query(&request.query) {
        Ok(document) => document,
        Err(error) => {
            let error = ServerError::from(error);
            return operation_errors(StatusCode::BAD_REQUEST, vec![error], "GRAPHQL_PARSE_FAILED");
        }
    };
    let operation = get_operation(&document, request.operation_name.as_deref());
    if let Some(operation) = operation {
        if is_get && operation.ty == OperationType::Mutation {
            let message = "Can only perform a mutation operation from a POST request.";
            let mut response = bad_request(StatusCode::METHOD_NOT_ALLOWED, message);
            response.headers_mut().insert(header::ALLOW, HeaderValue::from_static("POST"));
            return response;
        }
        // async-graphql only finds these while running, after earlier mutation fields ran.
        let missing = get_missing_variables(operation, &request.variables);
        if !missing.is_empty() {
            return operation_errors(StatusCode::OK, missing, "BAD_USER_INPUT");
        }
    }
    let mut response = schema.execute(request).await;
    let kinds: Vec<ErrorKind> = response.errors.iter().map(|error| classify(error, &document)).collect();
    if !kinds.is_empty() && !kinds.contains(&ErrorKind::Execution) {
        return request_errors(response.errors, &kinds);
    }
    for error in &mut response.errors {
        format_resolver_error(error);
    }
    let mut data = response.data.into_json().unwrap_or_default();
    let mut body = Map::new();
    if !response.errors.is_empty() {
        if data.is_null() {
            data = Value::Object(Map::new());
        }
        let paths: Vec<_> = response.errors.iter().map(|error| error.path.as_slice()).collect();
        if let (Some(types), Some(operation)) = (Types::from_sdl(&schema.sdl()), operation) {
            set_nulls(&mut data, &paths, &types, operation, &document);
        }
        body.insert("errors".into(), serde_json::to_value(&response.errors).unwrap_or_default());
    }
    body.insert("data".into(), data);
    json_response(StatusCode::OK, &body)
}

/// The operation that runs, chosen like the executor chooses it.
fn get_operation<'a>(document: &'a ExecutableDocument, name: Option<&str>) -> Option<&'a OperationDefinition> {
    let operation = match (&document.operations, name) {
        (DocumentOperations::Single(operation), _) => operation,
        (DocumentOperations::Multiple(operations), Some(name)) => operations.get(name)?,
        (DocumentOperations::Multiple(operations), None) if operations.len() == 1 => operations.values().next()?,
        (DocumentOperations::Multiple(_), None) => return None,
    };
    Some(&operation.node)
}

/// Non-null variables without a default that the request doesn't set, with graphql-js' messages.
fn get_missing_variables(operation: &OperationDefinition, variables: &Variables) -> Vec<ServerError> {
    operation
        .variable_definitions
        .iter()
        .filter(|definition| !definition.node.var_type.node.nullable && definition.node.default_value.is_none())
        .filter_map(|definition| {
            let (name, ty) = (&definition.node.name.node, &definition.node.var_type.node);
            let message = match variables.get(name) {
                None => format!("Variable \"${name}\" of required type \"{ty}\" was not provided."),
                Some(async_graphql::Value::Null) => format!("Variable \"${name}\" of non-null type \"{ty}\" must not be null."),
                Some(_) => return None,
            };
            Some(ServerError::new(message, Some(definition.pos)))
        })
        .collect()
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
    if message.starts_with("Variable ") && message.ends_with(" is not defined.") {
        return ErrorKind::BadInput;
    }
    if message.starts_with("Invalid value for argument") || message.starts_with("Failed to parse ") {
        if has_variable_at(document, &error.locations) {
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
fn request_errors(errors: Vec<ServerError>, kinds: &[ErrorKind]) -> Response {
    if kinds.contains(&ErrorKind::BadInput) {
        return operation_errors(StatusCode::OK, errors, "BAD_USER_INPUT");
    }
    let code = kinds
        .iter()
        .find_map(|kind| match kind {
            ErrorKind::Invalid(code) => Some(*code),
            _ => None,
        })
        .unwrap_or("GRAPHQL_VALIDATION_FAILED");
    operation_errors(StatusCode::BAD_REQUEST, errors, code)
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

/// Whether one of `locations` is an argument whose value has a variable.
fn has_variable_at(document: &ExecutableDocument, locations: &[Pos]) -> bool {
    let mut sets: Vec<&SelectionSet> =
        document.operations.iter().map(|(_, operation)| &operation.node.selection_set.node).collect();
    sets.extend(document.fragments.values().map(|fragment| &fragment.node.selection_set.node));
    locations.iter().any(|location| sets.iter().any(|set| has_variable_argument_at(set, *location)))
}

fn has_variable_argument_at(set: &SelectionSet, location: Pos) -> bool {
    set.items.iter().any(|selection| match &selection.node {
        Selection::Field(field) => {
            field.node.arguments.iter().any(|(name, value)| {
                (name.pos == location || value.pos == location) && has_variable(&value.node)
            }) || has_variable_argument_at(&field.node.selection_set.node, location)
        }
        Selection::InlineFragment(fragment) => has_variable_argument_at(&fragment.node.selection_set.node, location),
        Selection::FragmentSpread(_) => false,
    })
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
