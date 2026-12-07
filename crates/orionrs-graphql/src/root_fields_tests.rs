#![allow(clippy::unused_async, reason = "async-graphql resolvers must be async")]
//! Root fields selected twice run once, and errors have a `path`, in static and dynamic schemas.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_graphql::dynamic::{Field, FieldFuture, InputValue, Object as DynamicObject, Schema as DynamicSchema, TypeRef};
use async_graphql::{EmptySubscription, Object, PathSegment, Value};
use serde_json::json;

use crate::Apollo;

/// The mutation once directly, once in a fragment and once in an inline fragment, plus another
/// with other arguments.
const REPEATED: &str = "mutation { add(n: 1) ...More ... on Mutation { add(n: 1) } other: add(n: 2) }
    fragment More on Mutation { add(n: 1) }";

struct Query;

#[Object]
impl Query {
    async fn fail(&self) -> async_graphql::Result<Option<i32>> {
        Err("boom".into())
    }
}

struct Mutation(Arc<AtomicUsize>);

#[Object]
impl Mutation {
    async fn add(&self, n: i32) -> i32 {
        self.0.fetch_add(1, Ordering::SeqCst);
        n
    }
}

#[tokio::test]
async fn runs_a_root_field_selected_twice_once() {
    let runs = Arc::new(AtomicUsize::new(0));
    let schema = crate::schema(Query, Mutation(runs.clone()), EmptySubscription).finish();
    let response = schema.execute(REPEATED).await;
    assert!(response.errors.is_empty(), "{:?}", response.errors);
    assert_eq!(response.data.into_json().unwrap(), json!({"add": 1, "other": 2}));
    assert_eq!(runs.load(Ordering::SeqCst), 2);

    // Fields that conflict are left for validation, like before.
    let response = schema.execute("mutation { add(n: 1) add: add(n: 2) }").await;
    assert_eq!(response.errors.len(), 1);
    assert_eq!(runs.load(Ordering::SeqCst), 2);

    // A fragment used only at the root isn't left unused.
    let response = schema.execute("mutation { ...More } fragment More on Mutation { add(n: 3) }").await;
    assert!(response.errors.is_empty(), "{:?}", response.errors);
    assert_eq!(runs.load(Ordering::SeqCst), 3);
}

fn dynamic_schema(runs: Arc<AtomicUsize>) -> DynamicSchema {
    let query = DynamicObject::new("Query").field(Field::new("fail", TypeRef::named(TypeRef::INT), |_| {
        FieldFuture::new(async { Err::<Option<Value>, _>("boom".into()) })
    }));
    let add = Field::new("add", TypeRef::named_nn(TypeRef::INT), move |context| {
        let runs = runs.clone();
        FieldFuture::new(async move {
            runs.fetch_add(1, Ordering::SeqCst);
            Ok(Some(context.args.try_get("n")?.as_value().clone()))
        })
    })
    .argument(InputValue::new("n", TypeRef::named_nn(TypeRef::INT)));
    DynamicSchema::build("Query", Some("Mutation"), None)
        .register(query)
        .register(DynamicObject::new("Mutation").field(add))
        .extension(Apollo)
        .finish()
        .unwrap()
}

#[tokio::test]
async fn runs_repeated_root_fields_once_in_dynamic_schemas() {
    let runs = Arc::new(AtomicUsize::new(0));
    let schema = dynamic_schema(runs.clone());
    let response = schema.execute(REPEATED).await;
    assert!(response.errors.is_empty(), "{:?}", response.errors);
    assert_eq!(response.data.into_json().unwrap(), json!({"add": 1, "other": 2}));
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn errors_have_the_path_of_their_field() {
    let static_schema = crate::schema(Query, Mutation(Arc::default()), EmptySubscription).finish();
    let dynamic = dynamic_schema(Arc::default());
    for response in [static_schema.execute("{ fail }").await, dynamic.execute("{ fail }").await] {
        assert_eq!(response.errors.len(), 1);
        assert_eq!(response.errors[0].path, [PathSegment::Field("fail".into())]);
        assert_eq!(response.data.into_json().unwrap(), json!({"fail": null}));
    }
}
