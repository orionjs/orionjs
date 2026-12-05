use orionrs::mongo::bson::{DateTime, Document, doc};
use orionrs::mongo::mongodb::Database;
use orionrs::prelude::*;
use orionrs::pulse::ConnectOptions;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExampleProcessed {
    example_id: String,
}

#[derive(Deserialize)]
struct CountExamples {
    name: Option<String>,
}

#[derive(Serialize)]
struct ExamplesCount {
    count: u64,
}

/// `example.processed` (published by the JS processExample job) and the `countExamples`
/// request run here. The JS echoes (`example.created`, `getDataById`) keep running in Node.
pub fn echoes(db: &Database) -> Echoes {
    let examples = db.collection::<Document>("examples");
    let processed = examples.clone();
    Echoes::new()
        .pulse(ConnectOptions::new(db.clone(), "backend-base"))
        .event("example.processed", move |params: ExampleProcessed, _: EventContext| {
            let examples = processed.clone();
            async move {
                let update = doc! {"$set": {"processedAt": DateTime::now()}};
                examples.update_one(doc! {"_id": params.example_id}, update).await?;
                Ok(())
            }
        })
        .request("countExamples", move |params: CountExamples| {
            let examples = examples.clone();
            async move {
                let filter = params.name.map(|name| doc! {"name": name}).unwrap_or_default();
                let count = examples.count_documents(filter).await?;
                Ok(ExamplesCount { count })
            }
        })
}
