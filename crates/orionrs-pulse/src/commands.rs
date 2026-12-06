//! Unordered bulk `updateOne`s, sent as one `update` command like the JS driver's
//! `bulkWrite`. (The Rust driver's bulk write API needs MongoDB 8.)

use mongodb::Database;
use mongodb::bson::{Bson, Document, doc};

use crate::error::{PulseError, Result};

pub(crate) struct UpdateOne {
    pub filter: Document,
    pub update: Document,
    pub upsert: bool,
}

/// Runs the updates unordered. Returns the codes of the failed writes.
pub(crate) async fn bulk_update(
    database: &Database,
    collection: &str,
    updates: Vec<UpdateOne>,
) -> Result<Vec<i32>> {
    if updates.is_empty() {
        return Ok(Vec::new());
    }
    let updates: Vec<Bson> = updates
        .into_iter()
        .map(|update| {
            Bson::Document(doc! {
                "q": update.filter,
                "u": update.update,
                "upsert": update.upsert,
                "multi": false,
            })
        })
        .collect();
    let response =
        database.run_command(doc! {"update": collection, "updates": updates, "ordered": false}).await?;
    if let Ok(concern) = response.get_document("writeConcernError") {
        let message = concern.get_str("errmsg").unwrap_or("Write concern error");
        return Err(PulseError::Other(message.to_string()));
    }
    let codes = response
        .get_array("writeErrors")
        .map(|errors| {
            errors
                .iter()
                .filter_map(Bson::as_document)
                .map(|error| {
                    let code = crate::documents::bson_f64(error.get("code").unwrap_or(&Bson::Null)).unwrap_or(0.0);
                    i32::try_from(crate::documents::js_to_int(code)).unwrap_or(0)
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(codes)
}

/// Fails unless every failed write is a duplicate key error.
pub(crate) fn ignore_duplicate_keys(codes: &[i32]) -> Result<()> {
    match codes.iter().find(|code| **code != 11000) {
        Some(code) => Err(PulseError::Other(format!("Pulse bulk write failed with code {code}"))),
        None => Ok(()),
    }
}

/// Fails if any write failed.
pub(crate) fn fail_on_errors(codes: &[i32]) -> Result<()> {
    match codes.first() {
        Some(code) => Err(PulseError::Other(format!("Pulse bulk write failed with code {code}"))),
        None => Ok(()),
    }
}
