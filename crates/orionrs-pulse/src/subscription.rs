//! Creating subscription documents and converging their persisted settings
//! (`getOrCreateSubscription` in JS).

use mongodb::bson::{self, DateTime, Document, doc};
use mongodb::options::{Hint, ReturnDocument};

use crate::documents::{PersistedConfig, SubscriptionDocument, config_version_filter, new_id};
use crate::error::{PulseError, Result, configuration, is_duplicate_key};
use crate::indexes::{events_topic_sequence_key, subscriptions_group_topic_key};
use crate::options::{OffsetReset, ResolvedSubscribeOptions};
use crate::pulse::Inner;

impl Inner {
    async fn find_subscription(&self, topic: &str) -> Result<Option<SubscriptionDocument>> {
        Ok(self
            .collections
            .subscriptions
            .find_one(doc! {"consumerGroup": &self.options.consumer_group, "topic": topic})
            .hint(Hint::Keys(subscriptions_group_topic_key()))
            .await?)
    }

    async fn insert_subscription(
        &self,
        topic: &str,
        requested: &ResolvedSubscribeOptions,
    ) -> Result<SubscriptionDocument> {
        let now = DateTime::now();
        let mut candidate = doc! {
            "_id": new_id(),
            "consumerGroup": &self.options.consumer_group,
            "topic": topic,
        };
        candidate.extend(PersistedConfig::from_options(requested).to_document());
        candidate.insert("createdAt", now);
        candidate.insert("updatedAt", now);
        if requested.offset_reset == OffsetReset::Latest {
            let latest = self
                .collections
                .events
                .find_one(doc! {"topic": topic})
                .hint(Hint::Keys(events_topic_sequence_key()))
                .sort(doc! {"sequence": -1, "_id": -1})
                .await?;
            if let Some(latest) = latest {
                candidate.insert("cursorSequence", latest.sequence);
                candidate.insert("cursorSequenceEventId", latest.id);
            }
        }
        let subscriptions = self.collections.subscriptions.clone_with_type::<Document>();
        match subscriptions.insert_one(&candidate).await {
            Ok(_) => {
                Ok(bson::from_document(candidate).map_err(|error| PulseError::Other(error.to_string()))?)
            }
            Err(error) if is_duplicate_key(&error) => self.find_subscription(topic).await?.ok_or_else(|| {
                PulseError::Other(format!(
                    "Failed to create Pulse subscription for {}/{topic}.",
                    self.options.consumer_group
                ))
            }),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) async fn get_or_create_subscription(
        &self,
        topic: &str,
        requested: &ResolvedSubscribeOptions,
    ) -> Result<SubscriptionDocument> {
        let mut document = match self.find_subscription(topic).await? {
            Some(document) => document,
            None => self.insert_subscription(topic, requested).await?,
        };
        let group = &self.options.consumer_group;
        let desired = PersistedConfig::from_options(requested);

        loop {
            let existing_version = document.config_version.unwrap_or(0);
            if requested.config_version < existing_version {
                return Ok(document);
            }
            if requested.config_version == existing_version {
                let existing = PersistedConfig::from_document(&document);
                if existing == desired {
                    return Ok(document);
                }
                return Err(configuration(format!(
                    "Subscription configuration for {group}/{topic} does not match the persisted \
                     configuration at configVersion {existing_version}. Increase configVersion to change \
                     it. Existing={}, requested={}.",
                    existing.to_json(),
                    desired.to_json()
                )));
            }

            let mut filter = doc! {"_id": &document.id};
            filter.extend(config_version_filter(existing_version));
            let mut set = desired.to_document();
            set.insert("updatedAt", DateTime::now());
            let updated = self
                .collections
                .subscriptions
                .find_one_and_update(filter, doc! {"$set": set})
                .return_document(ReturnDocument::After)
                .await?;
            if let Some(updated) = updated {
                return Ok(updated);
            }
            document =
                self.collections.subscriptions.find_one(doc! {"_id": &document.id}).await?.ok_or_else(
                    || PulseError::Other(format!("Pulse subscription disappeared for {group}/{topic}.")),
                )?;
        }
    }
}
