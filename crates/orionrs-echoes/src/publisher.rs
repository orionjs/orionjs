use std::sync::{Arc, OnceLock};

use orionrs_core::{Error, ResultExt};
use orionrs_pulse::bson::doc;
use orionrs_pulse::{PublishedEvent, Pulse};
use serde::Serialize;

use crate::echo::EchoEvent;

/// Publishes echoes events (`publish` in JS). Cheap to clone; works once echoes started.
#[derive(Clone, Default)]
pub struct Publisher {
    pulse: Arc<OnceLock<Pulse>>,
}

impl std::fmt::Debug for Publisher {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Publisher").finish_non_exhaustive()
    }
}

impl Publisher {
    pub(crate) fn set(&self, pulse: Pulse) {
        let _ = self.pulse.set(pulse);
    }

    /// Publishes `{params}` to the topic of `P`, like `publish({topic, params})` in JS.
    pub async fn publish<P: EchoEvent + Serialize>(&self, params: &P) -> Result<PublishedEvent, Error> {
        self.publish_to(P::TOPIC, params).await
    }

    pub(crate) async fn publish_to(&self, topic: &str, params: impl Serialize) -> Result<PublishedEvent, Error> {
        let pulse = self
            .pulse
            .get()
            .ok_or_else(|| Error::internal("You must start echoes (with Pulse) to publish events"))?;
        // As JS publishes them: a `uuid::Uuid` is a string and an `orionrs_mongo::date` a date.
        let params = orionrs_mongo::date::to_bson_with_dates(&params).map_err(|error| Error::internal(error.to_string()))?;
        pulse.publish(topic, doc! {"params": params}).await.internal()
    }
}
