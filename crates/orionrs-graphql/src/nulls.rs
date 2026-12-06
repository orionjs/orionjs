//! Where a failed field leaves `null`, like graphql-js: on the field when it is nullable, or on
//! the closest nullable field or list item above it, or on all of `data`. `async-graphql` leaves
//! the failed field out instead.

use std::collections::HashMap;

use async_graphql::PathSegment;
use async_graphql::parser::parse_schema;
use async_graphql::parser::types::{
    BaseType, ExecutableDocument, OperationDefinition, OperationType, Selection, SelectionSet, Type, TypeKind,
    TypeSystemDefinition,
};
use serde_json::Value;

/// The output types of a schema: each field's type, by type and field name.
pub(crate) struct Types {
    fields: HashMap<String, HashMap<String, Type>>,
    query: String,
    mutation: String,
}

impl Types {
    pub(crate) fn from_sdl(sdl: &str) -> Option<Self> {
        let document = parse_schema(sdl).ok()?;
        let mut types = Self { fields: HashMap::new(), query: "Query".into(), mutation: "Mutation".into() };
        for definition in document.definitions {
            match definition {
                TypeSystemDefinition::Schema(schema) => {
                    if let Some(query) = schema.node.query {
                        types.query = query.node.to_string();
                    }
                    if let Some(mutation) = schema.node.mutation {
                        types.mutation = mutation.node.to_string();
                    }
                }
                TypeSystemDefinition::Type(definition) => {
                    let fields = match definition.node.kind {
                        TypeKind::Object(object) => object.fields,
                        TypeKind::Interface(interface) => interface.fields,
                        _ => continue,
                    };
                    let fields = fields.into_iter().map(|field| (field.node.name.node.to_string(), field.node.ty.node));
                    types.fields.insert(definition.node.name.node.to_string(), fields.collect());
                }
                TypeSystemDefinition::Directive(_) => {}
            }
        }
        Some(types)
    }
}

/// Sets the `null` of each failed path in `data`.
pub(crate) fn set_nulls(
    data: &mut Value,
    paths: &[&[PathSegment]],
    types: &Types,
    operation: &OperationDefinition,
    document: &ExecutableDocument,
) {
    let root = match operation.ty {
        OperationType::Mutation => &types.mutation,
        _ => &types.query,
    };
    for path in paths.iter().filter(|path| !path.is_empty()) {
        let nullable = get_nullable(path, types, root, &operation.selection_set.node, document);
        match nullable.iter().rposition(|nullable| *nullable) {
            Some(position) => set_null(data, &path[..=position]),
            None => *data = Value::Null,
        }
    }
}

/// Whether each position of `path` can be `null`. Positions whose type is unknown (a field of
/// a union member, for example) are taken as nullable.
fn get_nullable(
    path: &[PathSegment],
    types: &Types,
    root: &str,
    selection_set: &SelectionSet,
    document: &ExecutableDocument,
) -> Vec<bool> {
    let mut nullable = Vec::with_capacity(path.len());
    let mut parent = Some(root.to_string());
    let mut selections = Some(selection_set);
    let mut list_item: Option<Type> = None;
    for segment in path {
        let ty = match segment {
            PathSegment::Field(key) => {
                let field = selections.and_then(|selections| find_field(selections, key, document));
                let name = field.map_or(key.as_str(), |field| field.name.node.as_str());
                selections = field.map(|field| &field.selection_set.node);
                parent.as_ref().and_then(|parent| types.fields.get(parent)?.get(name)).cloned()
            }
            PathSegment::Index(_) => list_item.take(),
        };
        let Some(ty) = ty else { break };
        nullable.push(ty.nullable);
        (parent, list_item) = match ty.base {
            BaseType::Named(name) => (Some(name.to_string()), None),
            BaseType::List(item) => (None, Some(*item)),
        };
    }
    nullable.resize(path.len(), true);
    nullable
}

/// The field of a selection set with this response key (alias or name).
fn find_field<'a>(
    selections: &'a SelectionSet,
    key: &str,
    document: &'a ExecutableDocument,
) -> Option<&'a async_graphql::parser::types::Field> {
    selections.items.iter().find_map(|selection| match &selection.node {
        Selection::Field(field) => (field.node.response_key().node.as_str() == key).then_some(&field.node),
        Selection::InlineFragment(fragment) => find_field(&fragment.node.selection_set.node, key, document),
        Selection::FragmentSpread(spread) => {
            let fragment = document.fragments.get(&spread.node.fragment_name.node)?;
            find_field(&fragment.node.selection_set.node, key, document)
        }
    })
}

/// Sets `null` at `path`, unless a value above it is already missing or `null`.
fn set_null(data: &mut Value, path: &[PathSegment]) {
    let Some((last, parents)) = path.split_last() else { return };
    let mut current = data;
    for segment in parents {
        let next = match segment {
            PathSegment::Field(name) => current.get_mut(name.as_str()),
            PathSegment::Index(index) => current.get_mut(*index),
        };
        match next {
            Some(next) if !next.is_null() => current = next,
            _ => return,
        }
    }
    match (current, last) {
        (Value::Object(fields), PathSegment::Field(name)) => {
            fields.insert(name.clone(), Value::Null);
        }
        (Value::Array(items), PathSegment::Index(index)) => {
            if let Some(item) = items.get_mut(*index) {
                *item = Value::Null;
            }
        }
        _ => {}
    }
}
