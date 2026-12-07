#![allow(clippy::unused_async, reason = "async-graphql resolvers must be async")]
//! Errors have the `path` of their field, in static and dynamic schemas.

use async_graphql::dynamic::{Field, FieldFuture, Object as DynamicObject, Schema as DynamicSchema, TypeRef};
use async_graphql::{EmptyMutation, EmptySubscription, Object, PathSegment, Value};
use serde_json::json;

use crate::Apollo;

struct Query;

#[Object]
impl Query {
    async fn fail(&self) -> async_graphql::Result<Option<i32>> {
        Err("boom".into())
    }
}

fn dynamic_schema() -> DynamicSchema {
    let query = DynamicObject::new("Query").field(Field::new("fail", TypeRef::named(TypeRef::INT), |_| {
        FieldFuture::new(async { Err::<Option<Value>, _>("boom".into()) })
    }));
    DynamicSchema::build("Query", None, None).register(query).extension(Apollo).finish().unwrap()
}

#[tokio::test]
async fn errors_have_the_path_of_their_field() {
    let static_schema = crate::schema(Query, EmptyMutation, EmptySubscription).finish();
    let dynamic = dynamic_schema();
    for response in [static_schema.execute("{ fail }").await, dynamic.execute("{ fail }").await] {
        assert_eq!(response.errors.len(), 1);
        assert_eq!(response.errors[0].path, [PathSegment::Field("fail".into())]);
        assert_eq!(response.data.into_json().unwrap(), json!({"fail": null}));
    }
}
