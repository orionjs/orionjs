use std::time::Duration;

use orionrs::mongo::mongodb::Database;
use orionrs::prelude::*;

use crate::examples::Example;

/// `createExamples` moved here from the JS `ExampleJobs`. `processExample` is still in JS: the
/// host claims it and runs it in Node.
pub fn jobs(db: &Database) -> Jobs {
    let examples = db.collection::<Example>("examples");
    let create_examples = RecurrentJob::every("createExamples", Duration::from_secs(60), move |_| {
        let examples = examples.clone();
        async move {
            examples.insert_one(Example::new(orionrs::mongo::random_id())).await.internal()?;
            Ok(())
        }
    });
    Jobs::new(db.clone()).job(create_examples)
}
