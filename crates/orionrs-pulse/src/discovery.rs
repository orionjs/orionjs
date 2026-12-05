//! Discovery: the lease holder turns new events into deliveries and advances the cursor
//! (`discoverEvents`, `materializeDeliveries`, `materializeBatchDelivery` in JS).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use futures_util::{FutureExt, TryStreamExt};
use mongodb::bson::{self, Bson, DateTime, Document, Timestamp, doc};
use mongodb::options::{Hint, ReturnDocument};

use crate::commands::{UpdateOne, bulk_update, ignore_duplicate_keys};
use crate::coordinator::Coordinator;
use crate::documents::{EventDocument, SubscriptionDocument, new_id};
use crate::error::{PulseError, Result};
use crate::indexes::events_topic_sequence_key;
use crate::options::ReceiverMode;
use crate::pulse::{Inner, LocalSubscription};

const DISCOVERY_BATCH_SIZE: usize = 100;
const LEASE_CHECK_BATCH: usize = 25;

pub(crate) struct DiscoveryResult {
    pub discovered: bool,
    pub scanned: bool,
    pub has_more: bool,
}

const NOT_SCANNED: DiscoveryResult = DiscoveryResult { discovered: false, scanned: false, has_more: false };

/// Aborts the batch transaction when the discovery lease was lost.
struct LeaseLost;

fn pending_delivery(
    event_id: &str,
    topic: &str,
    group: &str,
    last: &EventDocument,
    created_at: DateTime,
) -> Document {
    doc! {
        "_id": new_id(),
        "eventId": event_id,
        "consumerGroup": group,
        "topic": topic,
        "eventCreatedAt": last.created_at,
        "eventSequence": last.sequence,
        "status": "v2-pending",
        "attempt": 0,
        "attemptId": new_id(),
        "attemptCreatedAt": created_at,
        "nextAttemptAt": created_at,
        "attempts": [],
        "createdAt": created_at,
        "updatedAt": created_at,
    }
}

fn cursor_match(subscription: &SubscriptionDocument) -> Document {
    let topic = &subscription.topic;
    match subscription.cursor_sequence {
        Some(cursor) => doc! {"$or": [
            {"topic": topic, "sequence": {"$gt": cursor}},
            {
                "topic": topic,
                "sequence": cursor,
                "_id": {"$gt": subscription.cursor_sequence_event_id.clone().unwrap_or_default()},
            },
        ]},
        None => doc! {"topic": topic},
    }
}

impl Inner {
    fn lease_token(&self, topic: &str) -> Option<String> {
        self.state().leases.get(topic).map(|lease| lease.lock_token.clone())
    }

    /// The current local subscription of the topic, if it still holds the expected lease.
    fn leased_local(&self, topic: &str, expected_token: Option<&String>) -> Option<Arc<LocalSubscription>> {
        let state = self.state();
        let local = state.locals.get(topic)?;
        let current_token = state.leases.get(topic).map(|lease| &lease.lock_token);
        if local.is_unsubscribed() || expected_token.is_none() || current_token != expected_token {
            return None;
        }
        Some(local.clone())
    }

    async fn fetch_new_events(
        &self,
        locals: &[Arc<LocalSubscription>],
        limits: &HashMap<String, usize>,
    ) -> Result<Vec<EventDocument>> {
        let branches: Vec<Vec<Document>> = locals
            .iter()
            .map(|local| {
                let limit = limits[&local.topic] as i64;
                vec![
                    doc! {"$match": cursor_match(&local.document())},
                    doc! {"$sort": {"sequence": 1, "_id": 1}},
                    doc! {"$limit": limit.saturating_add(1)},
                ]
            })
            .collect();
        let mut branches = branches.into_iter();
        let mut pipeline = branches.next().unwrap_or_default();
        let collection = self.collections.events.name().to_string();
        for branch in branches {
            pipeline.push(doc! {"$unionWith": {"coll": &collection, "pipeline": branch}});
        }
        let documents: Vec<Document> = self
            .collections
            .raw_events()
            .aggregate(pipeline)
            .hint(Hint::Keys(events_topic_sequence_key()))
            .await?
            .try_collect()
            .await?;
        documents
            .into_iter()
            .map(|document| {
                bson::from_document(document).map_err(|error| PulseError::Other(error.to_string()))
            })
            .collect()
    }

    pub(crate) async fn discover_events(
        &self,
        coordinator: &mut Coordinator,
        scan: bool,
    ) -> Result<DiscoveryResult> {
        self.refresh_discovery_leases().await?;
        if !scan {
            return Ok(NOT_SCANNED);
        }
        let locals = self.discovery_subscriptions_in_fair_batch(coordinator);
        if locals.is_empty() {
            return Ok(NOT_SCANNED);
        }

        let per_topic_limit = (DISCOVERY_BATCH_SIZE / locals.len()).max(1);
        let mut limits = HashMap::new();
        let mut batch_topics = HashSet::new();
        for local in &locals {
            let options = local.options();
            let limit = if options.receiver_mode == ReceiverMode::Batch {
                batch_topics.insert(local.topic.clone());
                usize::try_from(options.batch_size).unwrap_or(usize::MAX)
            } else {
                per_topic_limit
            };
            limits.insert(local.topic.clone(), limit);
        }

        let mut fetched_by_topic: HashMap<String, Vec<EventDocument>> = HashMap::new();
        for event in self.fetch_new_events(&locals, &limits).await? {
            fetched_by_topic.entry(event.topic.clone()).or_default().push(event);
        }
        let mut has_more = false;
        let mut events_by_topic: HashMap<String, Vec<EventDocument>> = HashMap::new();
        let mut discovered: Vec<EventDocument> = Vec::new();
        for local in &locals {
            let mut events = fetched_by_topic.remove(&local.topic).unwrap_or_default();
            let limit = limits[&local.topic];
            if events.len() > limit {
                has_more = true;
                events.truncate(limit);
            }
            discovered.extend(events.iter().cloned());
            events_by_topic.insert(local.topic.clone(), events);
        }

        let tokens: HashMap<String, Option<String>> =
            locals.iter().map(|local| (local.topic.clone(), self.lease_token(&local.topic))).collect();
        self.materialize_batch_topics(&locals, &batch_topics, &events_by_topic, &tokens).await?;
        self.materialize_single_topics(&discovered, &batch_topics, &tokens).await?;
        Ok(DiscoveryResult { discovered: !discovered.is_empty(), scanned: true, has_more })
    }

    async fn materialize_batch_topics(
        &self,
        locals: &[Arc<LocalSubscription>],
        batch_topics: &HashSet<String>,
        events_by_topic: &HashMap<String, Vec<EventDocument>>,
        tokens: &HashMap<String, Option<String>>,
    ) -> Result<()> {
        let mut since_refresh = 0;
        for local in locals {
            let topic = &local.topic;
            if !batch_topics.contains(topic) {
                continue;
            }
            let Some(events) = events_by_topic.get(topic).filter(|events| !events.is_empty()) else {
                continue;
            };
            if since_refresh >= LEASE_CHECK_BATCH {
                self.refresh_discovery_leases().await?;
                since_refresh = 0;
            }
            since_refresh += 1;

            let expected = tokens.get(topic).cloned().flatten();
            let Some(current) = self.leased_local(topic, expected.as_ref()) else { continue };
            let Some(expected) = expected else { continue };
            if current.options().receiver_mode != ReceiverMode::Batch {
                continue;
            }
            if let Some(advanced) = self.materialize_batch_delivery(&current, events, &expected).await? {
                current.update(advanced);
            }
        }
        Ok(())
    }

    async fn materialize_single_topics(
        &self,
        discovered: &[EventDocument],
        batch_topics: &HashSet<String>,
        tokens: &HashMap<String, Option<String>>,
    ) -> Result<()> {
        let mut latest: BTreeMap<String, EventDocument> = BTreeMap::new();
        let mut invalid: HashSet<String> = HashSet::new();
        let single: Vec<&EventDocument> =
            discovered.iter().filter(|event| !batch_topics.contains(&event.topic)).collect();
        for (index, chunk) in single.chunks(LEASE_CHECK_BATCH).enumerate() {
            if index > 0 {
                self.refresh_discovery_leases().await?;
            }
            let mut valid: Vec<&EventDocument> = Vec::new();
            for event in chunk {
                let expected = tokens.get(&event.topic).cloned().flatten();
                let local = self.leased_local(&event.topic, expected.as_ref());
                let is_single =
                    local.is_some_and(|local| local.options().receiver_mode == ReceiverMode::Single);
                if !is_single || invalid.contains(&event.topic) {
                    invalid.insert(event.topic.clone());
                    latest.remove(&event.topic);
                    continue;
                }
                valid.push(event);
            }
            self.materialize_deliveries(&valid).await?;
            for event in valid {
                latest.insert(event.topic.clone(), event.clone());
            }
        }

        for (topic, event) in latest {
            let Some(expected) = tokens.get(&topic).cloned().flatten() else { continue };
            let local = self.state().locals.get(&topic).cloned();
            let Some(local) = local.filter(|local| !local.is_unsubscribed()) else { continue };
            if invalid.contains(&topic) {
                continue;
            }
            let advanced = self
                .advance_discovery_cursor(&local.document(), event.sequence, &event.id, &expected)
                .await?;
            local.update(advanced);
        }
        Ok(())
    }

    /// One delivery for the events, and the cursor moved past them, in one transaction.
    async fn materialize_batch_delivery(
        &self,
        local: &LocalSubscription,
        events: &[EventDocument],
        expected_lock_token: &str,
    ) -> Result<Option<SubscriptionDocument>> {
        let Some(last) = events.last() else { return Ok(None) };
        let document = local.document();
        let created_at = DateTime::now();
        let mut candidate =
            pending_delivery(&last.id, &document.topic, &self.options.consumer_group, last, created_at);
        let event_ids: Vec<Bson> = events.iter().map(|event| Bson::from(&event.id)).collect();
        candidate.insert("eventIds", event_ids);

        let mut filter = doc! {"_id": &document.id, "discoveryLockToken": expected_lock_token};
        match document.cursor_sequence {
            Some(cursor) => {
                filter.insert("cursorSequence", cursor);
                match &document.cursor_sequence_event_id {
                    Some(id) => filter.insert("cursorSequenceEventId", id),
                    None => filter.insert("cursorSequenceEventId", doc! {"$exists": false}),
                };
            }
            None => {
                filter.insert("cursorSequence", doc! {"$exists": false});
            }
        }
        let update = doc! {"$set": {
            "cursorSequence": last.sequence,
            "cursorSequenceEventId": &last.id,
            "updatedAt": created_at,
        }};

        let collections = self.collections.clone();
        let mut session = self.client.start_session().await?;
        let context = (collections, candidate, filter, update);
        let result = session
            .start_transaction()
            .and_run(context, |session, (collections, candidate, filter, update)| {
                async move {
                    collections.raw_deliveries().insert_one(&*candidate).session(&mut *session).await?;
                    let advanced = collections
                        .subscriptions
                        .find_one_and_update(filter.clone(), update.clone())
                        .return_document(ReturnDocument::After)
                        .session(&mut *session)
                        .await?;
                    advanced.ok_or_else(|| mongodb::error::Error::custom(LeaseLost))
                }
                .boxed()
            })
            .await;
        match result {
            Ok(advanced) => {
                self.next_concurrent_claim_at.store(0, Ordering::SeqCst);
                Ok(Some(advanced))
            }
            Err(error) if error.get_custom::<LeaseLost>().is_some() => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// One delivery per event. Existing deliveries are kept.
    async fn materialize_deliveries(&self, events: &[&EventDocument]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let group = &self.options.consumer_group;
        let operations = events
            .iter()
            .map(|event| {
                let candidate = pending_delivery(&event.id, &event.topic, group, event, DateTime::now());
                UpdateOne {
                    filter: doc! {"consumerGroup": group, "eventId": &event.id},
                    update: doc! {"$setOnInsert": candidate},
                    upsert: true,
                }
            })
            .collect();
        self.next_concurrent_claim_at.store(0, Ordering::SeqCst);
        let name = self.collections.deliveries.name().to_string();
        ignore_duplicate_keys(&bulk_update(&self.database, &name, operations).await?)
    }

    async fn advance_discovery_cursor(
        &self,
        subscription: &SubscriptionDocument,
        sequence: Timestamp,
        event_id: &str,
        expected_lock_token: &str,
    ) -> Result<SubscriptionDocument> {
        let subscriptions = &self.collections.subscriptions;
        let current =
            || async { Ok::<_, PulseError>(subscriptions.find_one(doc! {"_id": &subscription.id}).await?) };
        if self.lease_token(&subscription.topic).as_deref() != Some(expected_lock_token) {
            return Ok(current().await?.unwrap_or_else(|| subscription.clone()));
        }
        let advanced = subscriptions
            .find_one_and_update(
                doc! {
                    "_id": &subscription.id,
                    "discoveryLockToken": expected_lock_token,
                    "$or": [
                        {"cursorSequence": {"$exists": false}},
                        {"cursorSequence": {"$lt": sequence}},
                        {"cursorSequence": sequence, "cursorSequenceEventId": {"$lt": event_id}},
                    ],
                },
                doc! {"$set": {
                    "cursorSequence": sequence,
                    "cursorSequenceEventId": event_id,
                    "updatedAt": DateTime::now(),
                }},
            )
            .return_document(ReturnDocument::After)
            .await?;
        if let Some(advanced) = advanced {
            return Ok(advanced);
        }
        current().await?.ok_or_else(|| {
            PulseError::Other(format!(
                "Pulse subscription disappeared for {}/{}.",
                subscription.consumer_group, subscription.topic
            ))
        })
    }
}
