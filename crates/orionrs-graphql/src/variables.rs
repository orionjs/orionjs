//! Variables the request doesn't send. In graphql-js an argument or input field set to a
//! nullable variable without a default that the request leaves out is not there: the resolver
//! gets it undefined (`MaybeUndefined::Undefined`), or the argument's default. `async-graphql`
//! gives it `null`, so an update that keeps fields left out would set them to `null` instead.
//! This leaves those arguments and input fields out of the document before it runs. In lists
//! they stay `null`, as in graphql-js.

use std::collections::HashSet;

use async_graphql::parser::types::{
    Directive, DocumentOperations, ExecutableDocument, FragmentDefinition, OperationDefinition, Selection, SelectionSet,
};
use async_graphql::{Name, Positioned, Variables};
use async_graphql_value::Value;

use crate::extension::get_operation;

/// Leaves out of `document` the arguments and input fields the operation sets to a variable
/// `variables` doesn't have. A variable definition used nowhere else goes too, so the document
/// still validates.
pub(crate) fn remove_missing_variables(document: &mut ExecutableDocument, operation_name: Option<&str>, variables: &Variables) {
    let Some(operation) = get_operation(document, operation_name) else { return };
    let missing: HashSet<Name> = operation
        .variable_definitions
        .iter()
        .map(|definition| &definition.node)
        .filter(|definition| definition.var_type.node.nullable && definition.default_value.is_none())
        .filter(|definition| !variables.contains_key(&definition.name.node))
        .map(|definition| definition.name.node.clone())
        .collect();
    if missing.is_empty() {
        return;
    }
    let fragments = get_fragment_names(&operation.selection_set.node, document);
    let used_before = get_used_variables(document);
    for (name, fragment) in &mut document.fragments {
        if fragments.contains(name) {
            remove_from_set(&mut fragment.node.selection_set.node, &missing);
        }
    }
    if let Some(operation) = get_operation_mut(document, operation_name) {
        remove_from_set(&mut operation.selection_set.node, &missing);
    }
    let used_after = get_used_variables(document);
    for ((operation, before), after) in get_operations_mut(document).into_iter().zip(used_before).zip(used_after) {
        operation.variable_definitions.retain(|definition| {
            let name = &definition.node.name.node;
            !before.contains(name) || after.contains(name)
        });
    }
}

fn get_operation_mut<'a>(document: &'a mut ExecutableDocument, name: Option<&str>) -> Option<&'a mut OperationDefinition> {
    let operation = match (&mut document.operations, name) {
        (DocumentOperations::Single(operation), _) => operation,
        (DocumentOperations::Multiple(operations), Some(name)) => operations.get_mut(name)?,
        (DocumentOperations::Multiple(operations), None) => operations.values_mut().next()?,
    };
    Some(&mut operation.node)
}

/// In the order [`get_used_variables`] lists them.
fn get_operations_mut(document: &mut ExecutableDocument) -> Vec<&mut OperationDefinition> {
    match &mut document.operations {
        DocumentOperations::Single(operation) => vec![&mut operation.node],
        DocumentOperations::Multiple(operations) => operations.values_mut().map(|operation| &mut operation.node).collect(),
    }
}

/// The variables each operation uses, with the fragments it spreads.
fn get_used_variables(document: &ExecutableDocument) -> Vec<HashSet<Name>> {
    let operations: Vec<&OperationDefinition> = match &document.operations {
        DocumentOperations::Single(operation) => vec![&operation.node],
        DocumentOperations::Multiple(operations) => operations.values().map(|operation| &operation.node).collect(),
    };
    operations
        .into_iter()
        .map(|operation| {
            let mut used = HashSet::new();
            add_directive_variables(&operation.directives, &mut used);
            add_set_variables(&operation.selection_set.node, &mut used);
            for name in get_fragment_names(&operation.selection_set.node, document) {
                if let Some(fragment) = document.fragments.get(&name) {
                    add_fragment_variables(&fragment.node, &mut used);
                }
            }
            used
        })
        .collect()
}

/// The fragments `set` spreads, directly or through other fragments.
fn get_fragment_names(set: &SelectionSet, document: &ExecutableDocument) -> HashSet<Name> {
    let mut names = HashSet::new();
    let mut pending = vec![set];
    while let Some(set) = pending.pop() {
        for selection in &set.items {
            match &selection.node {
                Selection::Field(field) => pending.push(&field.node.selection_set.node),
                Selection::InlineFragment(fragment) => pending.push(&fragment.node.selection_set.node),
                Selection::FragmentSpread(spread) => {
                    let name = &spread.node.fragment_name.node;
                    if names.insert(name.clone())
                        && let Some(fragment) = document.fragments.get(name)
                    {
                        pending.push(&fragment.node.selection_set.node);
                    }
                }
            }
        }
    }
    names
}

fn add_fragment_variables(fragment: &FragmentDefinition, used: &mut HashSet<Name>) {
    add_directive_variables(&fragment.directives, used);
    add_set_variables(&fragment.selection_set.node, used);
}

fn add_set_variables(set: &SelectionSet, used: &mut HashSet<Name>) {
    for selection in &set.items {
        match &selection.node {
            Selection::Field(field) => {
                for (_, value) in &field.node.arguments {
                    add_value_variables(&value.node, used);
                }
                add_directive_variables(&field.node.directives, used);
                add_set_variables(&field.node.selection_set.node, used);
            }
            Selection::InlineFragment(fragment) => {
                add_directive_variables(&fragment.node.directives, used);
                add_set_variables(&fragment.node.selection_set.node, used);
            }
            Selection::FragmentSpread(spread) => add_directive_variables(&spread.node.directives, used),
        }
    }
}

fn add_directive_variables(directives: &[Positioned<Directive>], used: &mut HashSet<Name>) {
    for directive in directives {
        for (_, value) in &directive.node.arguments {
            add_value_variables(&value.node, used);
        }
    }
}

fn add_value_variables(value: &Value, used: &mut HashSet<Name>) {
    match value {
        Value::Variable(name) => {
            used.insert(name.clone());
        }
        Value::List(items) => items.iter().for_each(|item| add_value_variables(item, used)),
        Value::Object(fields) => fields.values().for_each(|field| add_value_variables(field, used)),
        _ => {}
    }
}

/// Leaves out the field arguments and input fields set to a `missing` variable.
fn remove_from_set(set: &mut SelectionSet, missing: &HashSet<Name>) {
    for selection in &mut set.items {
        match &mut selection.node {
            Selection::Field(field) => {
                field.node.arguments.retain(|(_, value)| !is_missing(&value.node, missing));
                for (_, value) in &mut field.node.arguments {
                    remove_from_value(&mut value.node, missing);
                }
                remove_from_set(&mut field.node.selection_set.node, missing);
            }
            Selection::InlineFragment(fragment) => remove_from_set(&mut fragment.node.selection_set.node, missing),
            Selection::FragmentSpread(_) => {}
        }
    }
}

fn remove_from_value(value: &mut Value, missing: &HashSet<Name>) {
    match value {
        Value::Object(fields) => {
            fields.retain(|_, field| !is_missing(field, missing));
            fields.values_mut().for_each(|field| remove_from_value(field, missing));
        }
        Value::List(items) => items.iter_mut().for_each(|item| remove_from_value(item, missing)),
        _ => {}
    }
}

fn is_missing(value: &Value, missing: &HashSet<Name>) -> bool {
    matches!(value, Value::Variable(name) if missing.contains(name))
}
