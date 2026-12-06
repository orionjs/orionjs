//! The backend-base host. Routes, jobs and echoes declared here run in Rust; everything else
//! goes to the Orionjs app.

mod echoes;
mod events;
mod examples;
mod jobs;

use orionrs::mongo;
use orionrs::prelude::*;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let db = mongo::connect(env()).await?;
    let echoes = echoes::echoes(&db);

    App::new()
        .routes(examples::routes(&db, echoes.publisher()))
        .jobs(jobs::jobs(&db))
        .echoes(echoes)
        .node(Node::command("node build/index.js"))
        .run()
        .await?;
    Ok(())
}
