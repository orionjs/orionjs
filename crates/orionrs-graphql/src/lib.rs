//! GraphQL in Rust for Orionjs apps, on [`async_graphql`], answered like `@orion-js/graphql`
//! (Apollo Server 4), so clients of a JS GraphQL API keep working when it moves to Rust.
//!
//! The schema is a regular `async-graphql` schema. This crate reads and answers its HTTP
//! requests:
//!
//! - [`GraphQLRequest`] reads `POST` and `GET` requests with Apollo's CSRF prevention, and
//!   refuses batches like `@orion-js/graphql`.
//! - [`execute`] runs them and answers with Apollo's status codes and error codes. Resolver
//!   errors get the message and `extensions` of Orionjs errors, and a failed field is `null` (or
//!   the closest nullable field above it is), like in graphql-js.
//! - [`Date`] and [`BigInt`] are the `Date` and `integer` scalars of Orionjs schemas,
//!   [`Paginated`] the result of its paginated queries, and [`ParamsQuery`] the `params` query
//!   that `AutoForm` reads.
//!
//! ```no_run
//! use async_graphql::{EmptySubscription, Object, Schema};
//! use orionrs::prelude::*;
//! use orionrs_graphql::GraphQLRequest;
//!
//! #[derive(serde::Deserialize)]
//! struct Claims {
//!     sub: String,
//! }
//!
//! struct Query;
//!
//! #[Object]
//! impl Query {
//!     async fn me(&self, context: &async_graphql::Context<'_>) -> Result<Option<String>, Error> {
//!         let claims = context.data_opt::<Claims>().ok_or_else(|| Error::auth("Not logged in"))?;
//!         Ok(Some(claims.sub.clone()))
//!     }
//! }
//!
//! struct Mutation;
//!
//! #[Object]
//! impl Mutation {
//!     async fn rename(&self, name: String) -> Result<Option<String>, Error> {
//!         if name.is_empty() {
//!             return Err(Error::validation([("name", "required")]));
//!         }
//!         Ok(Some(name))
//!     }
//! }
//!
//! type AppSchema = Schema<Query, Mutation, EmptySubscription>;
//!
//! async fn graphql(State(schema): State<AppSchema>, jwt: Option<Jwt<Claims>>, request: GraphQLRequest) -> axum::response::Response {
//!     let request = match jwt {
//!         Some(Jwt(claims)) => request.data(claims),
//!         None => request,
//!     };
//!     orionrs_graphql::execute(&schema, request).await
//! }
//!
//! # async fn run() -> Result<(), orionrs::StartError> {
//! let schema = orionrs_graphql::schema(Query, Mutation, EmptySubscription).finish();
//! App::new()
//!     .routes(Router::new().route("/graphql", get(graphql).post(graphql)).with_state(schema))
//!     .run()
//!     .await
//! # }
//! ```
//!
//! Like Apollo Server in production, disable introspection with
//! `orionrs_graphql::schema(...).disable_introspection()` when `NODE_ENV` is `production`.

mod bigint;
mod date;
mod documents;
mod errors;
mod extension;
mod input;
mod options;
mod paginated;
mod params;
mod pubsub;
mod request;
mod response;
mod subscriptions;
mod variables;

pub use bigint::BigInt;
pub use date::Date;
pub use extension::Apollo;
pub use input::{Patch, ToBson, Trim, trim};
pub use options::{ErrorFormat, GraphQLOptions};
pub use paginated::{DefaultName, Paginated, PaginatedName, Pagination, paginated_id};
pub use params::{Params, ParamsQuery, ResolverInfo};
pub use pubsub::{PubSub, PubSubStream, channel_name};
pub use request::{GraphQLBatchRequest, GraphQLRequest};
pub use response::{execute, execute_batch};
pub use subscriptions::Subscriptions;

use async_graphql::{ObjectType, Schema, SchemaBuilder, SubscriptionType};

/// `Schema::build` with the [`Apollo`] extension, which [`execute`] needs to answer failed fields
/// and missing variables like Apollo.
pub fn schema<Query, Mutation, Subscription>(
    query: Query,
    mutation: Mutation,
    subscription: Subscription,
) -> SchemaBuilder<Query, Mutation, Subscription>
where
    Query: ObjectType + 'static,
    Mutation: ObjectType + 'static,
    Subscription: SubscriptionType + 'static,
{
    Schema::build(query, mutation, subscription).extension(Apollo)
}

#[cfg(test)]
mod error_path_tests;
#[cfg(test)]
mod subscriptions_tests;
#[cfg(test)]
mod tests;
