use orionrs::echoes::Publisher;
use orionrs::mongo::bson::{DateTime, doc};
use orionrs::mongo::mongodb::{Collection, Database};
use orionrs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::events::ExampleCreated;

/// The `examples` collection, written by the JS `ExampleRepository`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Example {
    #[serde(rename = "_id")]
    pub id: Id<Example>,
    pub name: String,
    #[serde(with = "orionrs::mongo::date")]
    pub created_at: DateTime,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_method: Option<String>,
    /// Set by the `example.processed` echo.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "orionrs::mongo::date::option")]
    pub processed_at: Option<DateTime>,
}

/// `typedId('ex')` in the JS `ExampleSchema`.
impl IdPrefix for Example {
    const PREFIX: &'static str = "ex";
}

impl Example {
    pub fn new(name: String) -> Self {
        Self {
            id: Id::new(),
            name,
            created_at: DateTime::now(),
            payment_method: None,
            processed_at: None,
        }
    }
}

/// The errors of the examples routes. Each one says what the client sees.
enum ExampleError {
    NotFound,
}

impl From<ExampleError> for Error {
    fn from(error: ExampleError) -> Self {
        match error {
            ExampleError::NotFound => Error::user("notFound", "Example not found"),
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub exp: u64,
}

#[derive(Clone)]
struct ExamplesState {
    examples: Collection<Example>,
    publisher: Publisher,
}

#[derive(Deserialize)]
struct CreateExample {
    name: String,
}

pub fn routes(db: &Database, publisher: Publisher) -> Router {
    let state = ExamplesState { examples: db.collection("examples"), publisher };
    Router::new()
        .route("/examples", post(create_example))
        .route("/example/{example_id}", get(get_example))
        .route("/rust/me", get(get_me))
        .with_state(state)
}

/// Replaces the JS route of the same path in `ExampleRoutes`.
async fn get_example(
    State(state): State<ExamplesState>,
    Path(example_id): Path<Id<Example>>,
) -> Result<Json<Example>> {
    let example = state
        .examples
        .find_one(doc! {"_id": example_id})
        .await
        .internal()?
        .ok_or(ExampleError::NotFound)?;
    Ok(Json(example))
}

/// Starts the whole chain: `example.created` runs in Node and schedules the JS
/// `processExample` job, which the host runs in Node; it publishes `example.processed`, which
/// runs here and sets `processedAt`.
async fn create_example(
    State(state): State<ExamplesState>,
    Json(input): Json<CreateExample>,
) -> Result<Json<Example>> {
    let example = Example::new(input.name);
    state.examples.insert_one(&example).await.internal()?;
    state.publisher.publish(&ExampleCreated { example_id: example.id.clone() }).await?;
    Ok(Json(example))
}

async fn get_me(Jwt(claims): Jwt<Claims>) -> Json<Claims> {
    Json(claims)
}
