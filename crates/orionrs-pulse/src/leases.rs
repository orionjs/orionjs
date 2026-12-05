//! Discovery leases: one process per consumer group and topic turns events into deliveries
//! (`refreshDiscoveryLeases` and friends in JS).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use futures_util::TryStreamExt;
use mongodb::bson::doc;
use mongodb::options::Hint;
use rand::Rng;

use crate::commands::{UpdateOne, bulk_update, fail_on_errors};
use crate::coordinator::{Coordinator, circular_batch};
use crate::documents::{SubscriptionDocument, date, new_id, now_ms};
use crate::error::Result;
use crate::indexes::subscriptions_group_topic_key;
use crate::pulse::{DiscoveryLease, Inner, LocalSubscription};

const DISCOVERY_TOPIC_BATCH_SIZE: usize = 50;

fn unset_lease() -> mongodb::bson::Document {
    doc! {"$unset": {"discoveryLockOwner": "", "discoveryLockToken": "", "discoveryLockedUntil": ""}}
}

impl Inner {
    async fn find_subscriptions(&self, topics: &HashSet<String>) -> Result<Vec<SubscriptionDocument>> {
        let topics: Vec<&String> = topics.iter().collect();
        Ok(self
            .collections
            .subscriptions
            .find(doc! {"consumerGroup": &self.options.consumer_group, "topic": {"$in": topics}})
            .hint(Hint::Keys(subscriptions_group_topic_key()))
            .await?
            .try_collect()
            .await?)
    }

    fn is_owned(&self, document: &SubscriptionDocument, now: i64) -> bool {
        document.discovery_lock_owner.as_deref() == Some(self.coordinator_id.as_str())
            && document.discovery_lock_token.is_some()
            && document.discovery_locked_until.is_some_and(|until| until.timestamp_millis() > now)
    }

    /// Renews the leases this process holds and takes the expired ones.
    pub(crate) async fn refresh_discovery_leases(&self) -> Result<()> {
        let now = now_ms();
        let renewal_window = (self.options.discovery_lock_timeout_ms / 3).max(1);
        let (revision, locals, active_topics) = {
            let mut state = self.state();
            let revision = state.local_revision;
            let locals: Vec<Arc<LocalSubscription>> =
                state.locals.values().filter(|local| !local.is_unsubscribed()).cloned().collect();
            let active: HashSet<String> = locals.iter().map(|local| local.topic.clone()).collect();
            state.leases.retain(|topic, _| active.contains(topic));
            if locals.is_empty() {
                state.discovery_refresh_at = i64::MAX;
                return Ok(());
            }
            let renewal_due = state
                .leases
                .values()
                .any(|lease| lease.locked_until.timestamp_millis() - now <= renewal_window);
            if !renewal_due && now < state.discovery_refresh_at {
                return Ok(());
            }
            (revision, locals, active)
        };

        let mut documents = self.find_subscriptions(&active_topics).await?;
        let operations = self.plan_lease_operations(&locals, &documents, now, renewal_window);
        if !operations.is_empty() {
            let name = self.collections.subscriptions.name().to_string();
            fail_on_errors(&bulk_update(&self.database, &name, operations).await?)?;
            documents = self.find_subscriptions(&active_topics).await?;
        }
        self.confirm_leases(documents, &active_topics, revision, now, renewal_window);
        Ok(())
    }

    /// The renewals and acquisitions to write, updating the local leases on the way.
    fn plan_lease_operations(
        &self,
        locals: &[Arc<LocalSubscription>],
        documents: &[SubscriptionDocument],
        now: i64,
        renewal_window: i64,
    ) -> Vec<UpdateOne> {
        let by_topic: HashMap<&str, &SubscriptionDocument> =
            documents.iter().map(|document| (document.topic.as_str(), document)).collect();
        let locked_until = date(now + self.options.discovery_lock_timeout_ms);
        let mut operations = Vec::new();
        let mut state = self.state();
        for local in locals {
            let Some(document) = by_topic.get(local.topic.as_str()).copied() else {
                state.leases.remove(&local.topic);
                continue;
            };
            local.update(document.clone());

            let mut lease = state.leases.get(&document.topic).cloned();
            if self.is_owned(document, now) && lease.is_none() {
                let observed = DiscoveryLease {
                    subscription_id: document.id.clone(),
                    lock_token: document.discovery_lock_token.clone().unwrap_or_default(),
                    locked_until: document.discovery_locked_until.unwrap_or(locked_until),
                };
                state.leases.insert(document.topic.clone(), observed.clone());
                lease = Some(observed);
            }
            if let Some(current) = &lease
                && (document.discovery_lock_token.as_deref() != Some(current.lock_token.as_str())
                    || document.discovery_locked_until.is_none_or(|until| until.timestamp_millis() <= now))
            {
                state.leases.remove(&document.topic);
                lease = None;
            }

            if let Some(mut lease) = lease {
                let Some(observed_until) = document.discovery_locked_until else {
                    state.leases.remove(&document.topic);
                    continue;
                };
                lease.locked_until = observed_until;
                if lease.locked_until.timestamp_millis() - now <= renewal_window {
                    operations.push(UpdateOne {
                        filter: doc! {"_id": &document.id, "discoveryLockToken": &lease.lock_token},
                        update: doc! {"$set": {
                            "discoveryLockOwner": &self.coordinator_id,
                            "discoveryLockedUntil": locked_until,
                        }},
                        upsert: false,
                    });
                }
                state.leases.insert(document.topic.clone(), lease);
                continue;
            }

            let lock_expired =
                document.discovery_locked_until.is_none_or(|until| until.timestamp_millis() <= now);
            if !lock_expired {
                continue;
            }
            operations.push(UpdateOne {
                filter: doc! {
                    "_id": &document.id,
                    "$or": [{"discoveryLockedUntil": {"$exists": false}}, {"discoveryLockedUntil": {"$lte": date(now)}}],
                },
                update: doc! {"$set": {
                    "discoveryLockOwner": &self.coordinator_id,
                    "discoveryLockToken": new_id(),
                    "discoveryLockedUntil": locked_until,
                }},
                upsert: false,
            });
        }
        operations
    }

    /// Keeps the leases the documents confirm and schedules the next refresh.
    fn confirm_leases(
        &self,
        documents: Vec<SubscriptionDocument>,
        active_topics: &HashSet<String>,
        revision: u64,
        now: i64,
        renewal_window: i64,
    ) {
        let mut state = self.state();
        let mut confirmed = HashSet::new();
        let mut earliest_foreign_expiry = i64::MAX;
        for document in documents {
            let Some(local) = state.locals.get(&document.topic).cloned() else { continue };
            if local.is_unsubscribed() {
                continue;
            }
            local.update(document.clone());
            if self.is_owned(&document, now) {
                confirmed.insert(document.topic.clone());
                let lease = DiscoveryLease {
                    subscription_id: document.id.clone(),
                    lock_token: document.discovery_lock_token.clone().unwrap_or_default(),
                    locked_until: document.discovery_locked_until.unwrap_or_else(|| date(now)),
                };
                state.leases.insert(document.topic.clone(), lease);
            } else if let Some(until) = document.discovery_locked_until {
                earliest_foreign_expiry = earliest_foreign_expiry.min(until.timestamp_millis());
            }
        }
        state.leases.retain(|topic, _| !active_topics.contains(topic) || confirmed.contains(topic));

        let earliest_renewal = state
            .leases
            .values()
            .map(|lease| lease.locked_until.timestamp_millis() - renewal_window)
            .min()
            .unwrap_or(i64::MAX);
        let poll = self.options.poll_interval_ms;
        let foreign_retry = if earliest_foreign_expiry == i64::MAX {
            i64::MAX
        } else {
            earliest_foreign_expiry + rand::thread_rng().gen_range(0..poll.max(1))
        };
        let next_refresh_at =
            earliest_renewal.min(foreign_retry).min(now + poll.max(self.options.discovery_lock_timeout_ms));
        if revision != state.local_revision {
            state.discovery_refresh_at = 0;
            drop(state);
            self.wake_coordinator();
        } else {
            state.discovery_refresh_at = next_refresh_at;
        }
    }

    /// The subscriptions this process leads, a fair batch at a time.
    pub(crate) fn discovery_subscriptions_in_fair_batch(
        &self,
        coordinator: &mut Coordinator,
    ) -> Vec<Arc<LocalSubscription>> {
        let state = self.state();
        let locals: Vec<Arc<LocalSubscription>> = state
            .locals
            .values()
            .filter(|local| !local.is_unsubscribed() && state.leases.contains_key(&local.topic))
            .cloned()
            .collect();
        let selected =
            circular_batch(&locals, coordinator.discovery_topic_offset, DISCOVERY_TOPIC_BATCH_SIZE);
        if !locals.is_empty() {
            coordinator.discovery_topic_offset =
                (coordinator.discovery_topic_offset + selected.len()) % locals.len();
        }
        selected
    }

    pub(crate) async fn release_discovery_lease_for_topic(&self, topic: &str) -> Result<()> {
        let Some(lease) = self.state().leases.remove(topic) else { return Ok(()) };
        self.collections
            .subscriptions
            .update_one(
                doc! {"_id": &lease.subscription_id, "discoveryLockToken": &lease.lock_token},
                unset_lease(),
            )
            .await?;
        Ok(())
    }

    pub(crate) async fn release_all_discovery_leases(&self) -> Result<()> {
        let leases: Vec<DiscoveryLease> = std::mem::take(&mut self.state().leases).into_values().collect();
        let operations = leases
            .into_iter()
            .map(|lease| UpdateOne {
                filter: doc! {"_id": lease.subscription_id, "discoveryLockToken": lease.lock_token},
                update: unset_lease(),
                upsert: false,
            })
            .collect();
        let name = self.collections.subscriptions.name().to_string();
        fail_on_errors(&bulk_update(&self.database, &name, operations).await?)
    }
}
