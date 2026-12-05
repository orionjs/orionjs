//! The collections and indexes, created and validated exactly like JS Pulse.

use std::time::Duration;

use futures_util::TryStreamExt;
use mongodb::bson::{Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};

use crate::documents::{DeliveryDocument, EventDocument, SubscriptionDocument, bson_f64};
use crate::error::{PulseError, Result, error_code};

pub(crate) fn events_topic_sequence_key() -> Document {
    doc! {"topic": 1, "sequence": 1, "_id": 1}
}

pub(crate) fn subscriptions_group_topic_key() -> Document {
    doc! {"consumerGroup": 1, "topic": 1}
}

pub(crate) fn deliveries_sequence_acquisition_key() -> Document {
    doc! {"consumerGroup": 1, "topic": 1, "status": 1, "eventSequence": 1, "eventId": 1}
}

pub(crate) fn deliveries_pending_key() -> Document {
    doc! {"consumerGroup": 1, "nextAttemptAt": 1, "createdAt": 1, "topic": 1}
}

pub(crate) fn deliveries_processing_key() -> Document {
    doc! {"consumerGroup": 1, "lockedUntil": 1, "topic": 1}
}

struct ExpectedIndex {
    name: &'static str,
    aliases: &'static [&'static str],
    key: Document,
    unique: bool,
    expire_after_seconds: Option<u64>,
    partial_filter_expression: Option<Document>,
}

impl ExpectedIndex {
    fn new(name: &'static str, key: Document) -> Self {
        Self {
            name,
            aliases: &[],
            key,
            unique: false,
            expire_after_seconds: None,
            partial_filter_expression: None,
        }
    }

    fn unique(mut self) -> Self {
        self.unique = true;
        self
    }

    fn ttl(mut self) -> Self {
        self.expire_after_seconds = Some(0);
        self
    }

    fn partial(mut self, aliases: &'static [&'static str], filter: Document) -> Self {
        self.aliases = aliases;
        self.partial_filter_expression = Some(filter);
        self
    }

    fn matches_name(&self, name: Option<&str>) -> bool {
        name.is_some_and(|name| name == self.name || self.aliases.contains(&name))
    }

    fn to_model(&self) -> IndexModel {
        let options = IndexOptions::builder()
            .name(self.name.to_string())
            .unique(self.unique.then_some(true))
            .expire_after(self.expire_after_seconds.map(Duration::from_secs))
            .partial_filter_expression(self.partial_filter_expression.clone())
            .build();
        IndexModel::builder().keys(self.key.clone()).options(options).build()
    }
}

fn events_indexes() -> Vec<ExpectedIndex> {
    vec![
        ExpectedIndex::new("pulse_events_topic_sequence_id", events_topic_sequence_key()),
        ExpectedIndex::new("pulse_events_expires_at_ttl", doc! {"expiresAt": 1}).ttl(),
    ]
}

fn subscriptions_indexes() -> Vec<ExpectedIndex> {
    vec![
        ExpectedIndex::new("pulse_subscriptions_group_topic_unique", subscriptions_group_topic_key())
            .unique(),
        ExpectedIndex::new(
            "pulse_subscriptions_discovery_lease",
            doc! {"consumerGroup": 1, "discoveryLockedUntil": 1},
        ),
    ]
}

fn deliveries_indexes() -> Vec<ExpectedIndex> {
    vec![
        ExpectedIndex::new("pulse_deliveries_group_event_unique", doc! {"consumerGroup": 1, "eventId": 1})
            .unique(),
        ExpectedIndex::new("pulse_deliveries_sequence_acquisition", deliveries_sequence_acquisition_key()),
        ExpectedIndex::new("pulse_deliveries_concurrent_pending", deliveries_pending_key())
            .partial(&["pulse_deliveries_v2_pending"], doc! {"status": "v2-pending"}),
        ExpectedIndex::new("pulse_deliveries_concurrent_processing", deliveries_processing_key())
            .partial(&["pulse_deliveries_v2_processing"], doc! {"status": "v2-processing"}),
        ExpectedIndex::new("pulse_deliveries_expires_at_ttl", doc! {"expiresAt": 1}).ttl(),
    ]
}

fn normalize_key(key: &Document) -> Vec<(String, f64)> {
    key.iter().map(|(field, direction)| (field.clone(), bson_f64(direction).unwrap_or(f64::NAN))).collect()
}

fn describe_expected(index: &ExpectedIndex) -> String {
    format!(
        "{{key: {:?}, unique: {}, expireAfterSeconds: {:?}, partialFilterExpression: {:?}}}",
        normalize_key(&index.key),
        index.unique,
        index.expire_after_seconds,
        index.partial_filter_expression
    )
}

fn describe_actual(index: &IndexModel) -> String {
    let options = index.options.clone().unwrap_or_default();
    format!(
        "{{key: {:?}, unique: {}, expireAfterSeconds: {:?}, sparse: {}, hidden: {}, partialFilterExpression: {:?}, collation: {:?}}}",
        normalize_key(&index.keys),
        options.unique.unwrap_or(false),
        options.expire_after.map(|ttl| ttl.as_secs()),
        options.sparse.unwrap_or(false),
        options.hidden.unwrap_or(false),
        options.partial_filter_expression,
        options.collation,
    )
}

fn validate_index(collection: &str, actual: &IndexModel, expected: &ExpectedIndex) -> Result<()> {
    let options = actual.options.clone().unwrap_or_default();
    let keys_match = normalize_key(&actual.keys) == normalize_key(&expected.key);
    let unique_matches = options.unique.unwrap_or(false) == expected.unique;
    let ttl_matches = options.expire_after.map(|ttl| ttl.as_secs()) == expected.expire_after_seconds;
    let partial_matches = options.partial_filter_expression == expected.partial_filter_expression;
    let default_semantics =
        !options.sparse.unwrap_or(false) && !options.hidden.unwrap_or(false) && options.collation.is_none();
    if keys_match && unique_matches && ttl_matches && partial_matches && default_semantics {
        return Ok(());
    }
    Err(PulseError::Index(format!(
        "Pulse index \"{}\" on \"{collection}\" is incompatible. Expected {}, found {}.",
        expected.name,
        describe_expected(expected),
        describe_actual(actual)
    )))
}

async fn list_indexes<T: Send + Sync>(collection: &Collection<T>) -> Result<Vec<IndexModel>> {
    Ok(collection.list_indexes().await?.try_collect().await?)
}

fn find_existing<'a>(existing: &'a [IndexModel], expected: &ExpectedIndex) -> Option<&'a IndexModel> {
    existing.iter().find(|index| {
        expected.matches_name(index.options.as_ref().and_then(|options| options.name.as_deref()))
    })
}

async fn ensure_indexes<T: Send + Sync>(
    collection: &Collection<T>,
    expected: Vec<ExpectedIndex>,
) -> Result<()> {
    let name = collection.name().to_string();
    let existing = list_indexes(collection).await?;
    for index in &expected {
        if let Some(actual) = find_existing(&existing, index) {
            validate_index(&name, actual, index)?;
        }
    }

    let missing: Vec<&ExpectedIndex> =
        expected.iter().filter(|index| find_existing(&existing, index).is_none()).collect();
    if !missing.is_empty()
        && let Err(error) = collection.create_indexes(missing.iter().map(|index| index.to_model())).await
    {
        let existing = list_indexes(collection).await?;
        let unresolved: Vec<String> = missing
            .iter()
            .filter(|index| find_existing(&existing, index).is_none())
            .map(|index| format!("\"{}\"", index.name))
            .collect();
        if !unresolved.is_empty() {
            return Err(PulseError::Index(format!(
                "Failed to create Pulse index{} {} on \"{name}\". MongoDB: {error}",
                if unresolved.len() == 1 { "" } else { "es" },
                unresolved.join(", ")
            )));
        }
    }

    let existing = list_indexes(collection).await?;
    for index in &expected {
        let Some(actual) = find_existing(&existing, index) else {
            return Err(PulseError::Index(format!(
                "Pulse index \"{}\" is missing from \"{name}\".",
                index.name
            )));
        };
        validate_index(&name, actual, index)?;
    }
    Ok(())
}

async fn ensure_collection(database: &Database, name: &str) -> Result<()> {
    let names = database.list_collection_names().filter(doc! {"name": name}).await?;
    if !names.is_empty() {
        return Ok(());
    }
    match database.create_collection(name).await {
        Err(error) if error_code(&error) != Some(48) => Err(error.into()),
        _ => Ok(()),
    }
}

#[derive(Clone)]
pub(crate) struct Collections {
    pub events: Collection<EventDocument>,
    pub subscriptions: Collection<SubscriptionDocument>,
    pub deliveries: Collection<DeliveryDocument>,
}

impl Collections {
    pub fn raw_events(&self) -> Collection<Document> {
        self.events.clone_with_type()
    }

    pub fn raw_deliveries(&self) -> Collection<Document> {
        self.deliveries.clone_with_type()
    }
}

pub(crate) async fn create_collections_and_indexes(database: &Database, prefix: &str) -> Result<Collections> {
    let names =
        [format!("{prefix}.events"), format!("{prefix}.subscriptions"), format!("{prefix}.deliveries")];
    futures_util::future::try_join_all(names.iter().map(|name| ensure_collection(database, name))).await?;

    let collections = Collections {
        events: database.collection(&names[0]),
        subscriptions: database.collection(&names[1]),
        deliveries: database.collection(&names[2]),
    };
    futures_util::try_join!(
        ensure_indexes(&collections.events, events_indexes()),
        ensure_indexes(&collections.subscriptions, subscriptions_indexes()),
        ensure_indexes(&collections.deliveries, deliveries_indexes()),
    )?;
    Ok(collections)
}
