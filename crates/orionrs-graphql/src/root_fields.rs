//! Root fields selected more than once run once, like graphql-js, which groups the fields of a
//! selection set by response key (`CollectFields`) before running them. `async-graphql` runs
//! each selection, so a mutation selected twice (directly and in a fragment) ran twice.
//!
//! The root selection set of each operation is rewritten before validation: its fragments
//! (always applicable on a root type) are inlined, and fields with the same response key, name
//! and arguments are merged into the first one, with their selections joined. Selections with
//! directives (`@include`, `@skip`) and fields that conflict are left as they are, for
//! validation to judge.

use std::collections::{HashMap, HashSet};

use async_graphql::Name;
use async_graphql::parser::Positioned;
use async_graphql::parser::types::{DocumentOperations, ExecutableDocument, Field, FragmentDefinition, Selection, SelectionSet};

pub(crate) fn merge_root_fields(document: &mut ExecutableDocument) {
    let reachable_before = reachable_fragments(document);
    let fragments = &document.fragments;
    let mut operations: Vec<_> = match &mut document.operations {
        DocumentOperations::Single(operation) => vec![operation],
        DocumentOperations::Multiple(operations) => operations.values_mut().collect(),
    };
    for operation in &mut operations {
        let selection_set = &mut operation.node.selection_set.node;
        let items = std::mem::take(&mut selection_set.items);
        let mut merged = Vec::with_capacity(items.len());
        collect(items, fragments, &mut Vec::new(), &mut merged);
        selection_set.items = merged;
    }
    // A fragment used only at the root is now inlined: drop it, or validation would find it unused.
    let reachable_after = reachable_fragments(document);
    document.fragments.retain(|name, _| reachable_after.contains(name) || !reachable_before.contains(name));
}

/// Adds `items` to `merged`, inlining fragments and merging fields with the same key.
fn collect(
    items: Vec<Positioned<Selection>>,
    fragments: &HashMap<Name, Positioned<FragmentDefinition>>,
    inlining: &mut Vec<Name>,
    merged: &mut Vec<Positioned<Selection>>,
) {
    for item in items {
        match item.node {
            Selection::Field(field) if field.node.directives.is_empty() => merge_field(field, merged),
            Selection::FragmentSpread(spread)
                if spread.node.directives.is_empty() && !inlining.contains(&spread.node.fragment_name.node) =>
            {
                let name = spread.node.fragment_name.node.clone();
                match fragments.get(&name) {
                    Some(fragment) if fragment.node.directives.is_empty() => {
                        inlining.push(name);
                        collect(fragment.node.selection_set.node.items.clone(), fragments, inlining, merged);
                        inlining.pop();
                    }
                    _ => merged.push(Positioned::new(Selection::FragmentSpread(spread), item.pos)),
                }
            }
            Selection::InlineFragment(fragment) if fragment.node.directives.is_empty() => {
                collect(fragment.node.selection_set.node.items, fragments, inlining, merged);
            }
            node => merged.push(Positioned::new(node, item.pos)),
        }
    }
}

/// Merges `field` into an earlier field with its response key, name and arguments, or adds it.
fn merge_field(field: Positioned<Field>, merged: &mut Vec<Positioned<Selection>>) {
    let earlier = merged.iter_mut().find_map(|item| match &mut item.node {
        Selection::Field(earlier) if earlier.node.directives.is_empty() && is_same_field(&earlier.node, &field.node) => {
            Some(earlier)
        }
        _ => None,
    });
    if let Some(earlier) = earlier {
        earlier.node.selection_set.node.items.extend(field.node.selection_set.node.items);
    } else {
        let pos = field.pos;
        merged.push(Positioned::new(Selection::Field(field), pos));
    }
}

fn is_same_field(earlier: &Field, field: &Field) -> bool {
    earlier.response_key().node == field.response_key().node
        && earlier.name.node == field.name.node
        && arguments(earlier) == arguments(field)
}

/// The arguments of a field by name, whatever order they were written in.
fn arguments(field: &Field) -> Vec<(&str, &async_graphql_value::Value)> {
    let mut arguments: Vec<_> = field.arguments.iter().map(|(name, value)| (name.node.as_str(), &value.node)).collect();
    arguments.sort_by_key(|(name, _)| *name);
    arguments
}

/// The fragments the operations use, directly or through other fragments.
fn reachable_fragments(document: &ExecutableDocument) -> HashSet<Name> {
    let mut reachable = HashSet::new();
    let mut pending: Vec<&SelectionSet> = document.operations.iter().map(|(_, operation)| &operation.node.selection_set.node).collect();
    while let Some(selection_set) = pending.pop() {
        for item in &selection_set.items {
            match &item.node {
                Selection::Field(field) => pending.push(&field.node.selection_set.node),
                Selection::InlineFragment(fragment) => pending.push(&fragment.node.selection_set.node),
                Selection::FragmentSpread(spread) => {
                    let name = &spread.node.fragment_name.node;
                    if reachable.insert(name.clone())
                        && let Some(fragment) = document.fragments.get(name)
                    {
                        pending.push(&fragment.node.selection_set.node);
                    }
                }
            }
        }
    }
    reachable
}
