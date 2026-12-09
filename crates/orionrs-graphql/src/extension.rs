//! The parts of graphql-js' execution that `async-graphql` does differently, as an extension:
//!
//! - a failed field is `null`, or the closest nullable field or list item above it is, or all
//!   of `data` (`async-graphql` leaves the failed field out);
//! - required variables are checked after validation and before anything runs (`async-graphql`
//!   finds a missing one when it reaches it, after earlier mutation fields ran);
//! - a mutation stops at the first root field that fails without a `null`;
//! - an argument set to a variable the request doesn't send is left out, not `null`
//!   ([`crate::variables`]);
//! - an error of a field has the field's `path`, also in dynamic schemas (whose resolvers'
//!   errors `async-graphql` leaves without one).
//!
//! It also reuses the parsed document of a query text it already parsed ([`crate::documents`]).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_graphql::extensions::{
    Extension, ExtensionContext, ExtensionFactory, NextExecute, NextParseQuery, NextPrepareRequest, NextResolve,
    NextValidation, ResolveInfo,
};
use async_graphql::parser::types::{DocumentOperations, ExecutableDocument, OperationDefinition, OperationType};
use async_graphql::{PathSegment, QueryPathNode, QueryPathSegment, Request, Response, ServerError, ServerResult, ValidationResult, Value, Variables};

use crate::documents::set_parsed_query;
use crate::errors::log_resolver_error;
use crate::variables::remove_missing_variables;

/// The extension [`crate::schema`] adds. Add it yourself with
/// `Schema::build(...).extension(orionrs_graphql::Apollo)` to build the schema another way,
/// before other extensions, so it sees the request they prepare.
#[derive(Debug, Clone, Copy, Default)]
pub struct Apollo;

impl ExtensionFactory for Apollo {
    fn create(&self) -> Arc<dyn Extension> {
        Arc::new(ApolloExtension::default())
    }
}

#[derive(Default)]
struct ApolloExtension {
    state: Mutex<State>,
    is_mutation: AtomicBool,
    /// A root field failed without a `null`: the rest of a mutation doesn't run.
    root_failed: AtomicBool,
    /// How many paths `state.failed` has, read without the lock: with none, a field that
    /// resolved has nothing to do here (most fields).
    pending_failures: AtomicUsize,
}

#[derive(Default)]
struct State {
    operation_name: Option<String>,
    /// Required variables the request doesn't set, answered once the document validates.
    missing_variables: Vec<ServerError>,
    /// Errors of failed fields, which this extension answers as `null` instead of failing them.
    errors: Vec<ServerError>,
    /// Paths of non-null fields and list items that failed, for the field above to handle.
    failed: Vec<Vec<String>>,
    /// Paths answered `null`, set again once async-graphql merges fields selected twice.
    nulled: Vec<Vec<String>>,
}

impl ApolloExtension {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_graphql::async_trait::async_trait]
impl Extension for ApolloExtension {
    async fn prepare_request(
        &self,
        ctx: &ExtensionContext<'_>,
        request: Request,
        next: NextPrepareRequest<'_>,
    ) -> ServerResult<Request> {
        let mut request = next.run(ctx, request).await?;
        self.state().operation_name.clone_from(&request.operation_name);
        set_parsed_query(&mut request);
        Ok(request)
    }

    async fn parse_query(
        &self,
        ctx: &ExtensionContext<'_>,
        query: &str,
        variables: &Variables,
        next: NextParseQuery<'_>,
    ) -> ServerResult<ExecutableDocument> {
        let mut document = next.run(ctx, query, variables).await?;
        let mut state = self.state();
        if let Some(operation) = get_operation(&document, state.operation_name.as_deref()) {
            self.is_mutation.store(operation.ty == OperationType::Mutation, Ordering::SeqCst);
            state.missing_variables = get_missing_variables(operation, variables);
        }
        remove_missing_variables(&mut document, state.operation_name.as_deref(), variables);
        Ok(document)
    }

    async fn validation(
        &self,
        ctx: &ExtensionContext<'_>,
        next: NextValidation<'_>,
    ) -> Result<ValidationResult, Vec<ServerError>> {
        let result = next.run(ctx).await?;
        let missing = std::mem::take(&mut self.state().missing_variables);
        if missing.is_empty() { Ok(result) } else { Err(missing) }
    }

    async fn execute(&self, ctx: &ExtensionContext<'_>, operation_name: Option<&str>, next: NextExecute<'_>) -> Response {
        let mut response = next.run(ctx, operation_name).await;
        let mut state = self.state();
        response.errors.append(&mut state.errors);
        if state.failed.iter().any(|path| path.len() == 1) {
            response.data = Value::Null;
        }
        for path in &state.nulled {
            set_null(&mut response.data, path);
        }
        response
    }

    async fn resolve(
        &self,
        ctx: &ExtensionContext<'_>,
        info: ResolveInfo<'_>,
        next: NextResolve<'_>,
    ) -> ServerResult<Option<Value>> {
        let path_node = info.path_node;
        let is_root = path_node.parent.is_none();
        let parent_type = info.parent_type;
        let return_type = info.return_type;
        // The schema's name, not the alias the query gave it (`session: loginWithCode`).
        let field_name = info.name;
        let is_list_item = matches!(path_node.segment, QueryPathSegment::Index(_));
        // Like graphql-js, a mutation stops at the first root field that fails without a null.
        if is_root && self.is_mutation.load(Ordering::SeqCst) && self.root_failed.load(Ordering::SeqCst) {
            return Ok(Some(Value::Null));
        }
        let result = next.run(ctx, info).await;
        // Nothing failed here or below it: the value as it is, without building paths.
        if result.is_ok() && self.pending_failures.load(Ordering::SeqCst) == 0 {
            return result;
        }
        let path = path_node.to_string_vec();
        let mut state = self.state();
        let (value, mut failed) = match result {
            Ok(value) => (value, false),
            Err(mut error) => {
                if error.path.is_empty() {
                    error.path = path_segments(path_node);
                }
                log_resolver_error(&error, field_name, (!is_root).then_some(parent_type));
                state.errors.push(error);
                (None, true)
            }
        };
        let failed_children = take_failed_children(&mut state.failed, &path);
        if !failed_children.is_empty() {
            match (&value, list_item_is_nullable(return_type)) {
                // Failed items of a list of nullable items are null; the list stays.
                (Some(Value::List(_)), Some(true)) => {
                    let items = failed_children.into_iter().map(|child| [path.as_slice(), &[child]].concat());
                    state.nulled.extend(items);
                }
                _ => failed = true,
            }
        }
        if !failed {
            self.pending_failures.store(state.failed.len(), Ordering::SeqCst);
            return Ok(value);
        }
        // A list item's nullability is its list's: the field above decides.
        if is_list_item || return_type.ends_with('!') {
            if is_root {
                self.root_failed.store(true, Ordering::SeqCst);
            }
            state.failed.push(path);
        } else {
            state.nulled.push(path);
        }
        self.pending_failures.store(state.failed.len(), Ordering::SeqCst);
        // `Some`: list items must have a value.
        Ok(Some(Value::Null))
    }
}

/// The path of a field as an error's `path`.
fn path_segments(node: &QueryPathNode<'_>) -> Vec<PathSegment> {
    let mut segments = Vec::new();
    let mut node = Some(node);
    while let Some(current) = node {
        segments.push(match current.segment {
            QueryPathSegment::Name(name) => PathSegment::Field(name.to_string()),
            QueryPathSegment::Index(index) => PathSegment::Index(index),
        });
        node = current.parent;
    }
    segments.reverse();
    segments
}

/// Sets `null` at `path` in `data`, if it is still there.
fn set_null(data: &mut Value, path: &[String]) {
    if let Some(value) = path.iter().try_fold(data, |value, segment| get_child(value, segment)) {
        *value = Value::Null;
    }
}

fn get_child<'a>(value: &'a mut Value, segment: &str) -> Option<&'a mut Value> {
    match value {
        Value::Object(fields) => fields.get_mut(segment),
        Value::List(items) => items.get_mut(segment.parse::<usize>().ok()?),
        _ => None,
    }
}

/// The last segment of the failed paths right below `path`, removed from `failed`.
fn take_failed_children(failed: &mut Vec<Vec<String>>, path: &[String]) -> Vec<String> {
    let mut children = Vec::new();
    failed.retain(|failed| {
        let is_child = failed.len() == path.len() + 1 && failed.starts_with(path);
        if is_child {
            children.extend(failed.last().cloned());
        }
        !is_child
    });
    children
}

/// For a list type (`[Item]!`), whether its items can be `null`.
fn list_item_is_nullable(return_type: &str) -> Option<bool> {
    let item = return_type.trim_end_matches('!').strip_prefix('[')?.strip_suffix(']')?;
    Some(!item.ends_with('!'))
}

/// The operation that runs, chosen like the executor chooses it.
pub(crate) fn get_operation<'a>(document: &'a ExecutableDocument, name: Option<&str>) -> Option<&'a OperationDefinition> {
    let operation = match (&document.operations, name) {
        (DocumentOperations::Single(operation), None) => operation,
        (DocumentOperations::Multiple(operations), Some(name)) => operations.get(name)?,
        (DocumentOperations::Multiple(operations), None) if operations.len() == 1 => operations.values().next()?,
        // An anonymous operation with a name, or several without one: the executor refuses it.
        _ => return None,
    };
    Some(&operation.node)
}

/// Non-null variables the request leaves out (without a default) or sets to `null`, with
/// graphql-js' messages.
fn get_missing_variables(operation: &OperationDefinition, variables: &Variables) -> Vec<ServerError> {
    operation
        .variable_definitions
        .iter()
        .filter(|definition| !definition.node.var_type.node.nullable)
        .filter_map(|definition| {
            let (name, ty) = (&definition.node.name.node, &definition.node.var_type.node);
            let message = match variables.get(name) {
                None if definition.node.default_value.is_none() => {
                    format!("Variable \"${name}\" of required type \"{ty}\" was not provided.")
                }
                Some(Value::Null) => format!("Variable \"${name}\" of non-null type \"{ty}\" must not be null."),
                _ => return None,
            };
            Some(ServerError::new(message, Some(definition.pos)))
        })
        .collect()
}
