//! The parts of graphql-js' execution that `async-graphql` does differently, as an extension:
//!
//! - a failed field is `null`, or the closest nullable field or list item above it is, or all
//!   of `data` (`async-graphql` leaves the failed field out);
//! - required variables are checked after validation and before anything runs (`async-graphql`
//!   finds a missing one when it reaches it, after earlier mutation fields ran);
//! - a mutation stops at the first root field that fails without a `null`.

use std::sync::{Arc, Mutex, PoisonError};

use async_graphql::extensions::{
    Extension, ExtensionContext, ExtensionFactory, NextExecute, NextParseQuery, NextPrepareRequest, NextResolve,
    NextValidation, ResolveInfo,
};
use async_graphql::parser::types::{DocumentOperations, ExecutableDocument, OperationDefinition};
use async_graphql::{QueryPathSegment, Request, Response, ServerError, ServerResult, ValidationResult, Value, Variables};

/// The extension [`crate::schema`] adds. Add it yourself with
/// `Schema::build(...).extension(orionrs_graphql::Apollo)` to build the schema another way.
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
        let request = next.run(ctx, request).await?;
        self.state().operation_name.clone_from(&request.operation_name);
        Ok(request)
    }

    async fn parse_query(
        &self,
        ctx: &ExtensionContext<'_>,
        query: &str,
        variables: &Variables,
        next: NextParseQuery<'_>,
    ) -> ServerResult<ExecutableDocument> {
        let document = next.run(ctx, query, variables).await?;
        let mut state = self.state();
        if let Some(operation) = get_operation(&document, state.operation_name.as_deref()) {
            state.missing_variables = get_missing_variables(operation, variables);
        }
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
        let path = info.path_node.to_string_vec();
        let return_type = info.return_type;
        let is_list_item = matches!(info.path_node.segment, QueryPathSegment::Index(_));
        // Like graphql-js, a mutation stops at the first root field that fails without a null.
        if path.len() == 1 && self.state().failed.iter().any(|failed| failed.len() == 1) {
            return Ok(Some(Value::Null));
        }
        let result = next.run(ctx, info).await;
        let mut state = self.state();
        let (value, mut failed) = match result {
            Ok(value) => (value, false),
            Err(error) => {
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
            return Ok(value);
        }
        // A list item's nullability is its list's: the field above decides.
        if is_list_item || return_type.ends_with('!') {
            state.failed.push(path);
        } else {
            state.nulled.push(path);
        }
        // `Some`: list items must have a value.
        Ok(Some(Value::Null))
    }
}

/// Sets `null` at `path` in `data`, if it is still there.
fn set_null(data: &mut Value, path: &[String]) {
    let Some((last, parents)) = path.split_last() else { return };
    let mut current = data;
    for segment in parents {
        let next = match current {
            Value::Object(fields) => fields.get_mut(segment.as_str()),
            Value::List(items) => segment.parse::<usize>().ok().and_then(|index| items.get_mut(index)),
            _ => None,
        };
        let Some(next) = next else { return };
        current = next;
    }
    match current {
        Value::Object(fields) => {
            if let Some(value) = fields.get_mut(last.as_str()) {
                *value = Value::Null;
            }
        }
        Value::List(items) => {
            if let Some(item) = last.parse::<usize>().ok().and_then(|index| items.get_mut(index)) {
                *item = Value::Null;
            }
        }
        _ => {}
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
