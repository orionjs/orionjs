use std::sync::{Arc, OnceLock};

use orionrs_core::{Error, ResultExt};
use orionrs_pulse::bson::spec::BinarySubtype;
use orionrs_pulse::bson::{Binary, Bson, doc};
use orionrs_pulse::{PublishedEvent, Pulse};
use prost::Message;
use serde::Serialize;

use crate::echo::EchoEvent;
use crate::protobuf;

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

    /// Publishes `params` encoded as binary Protobuf (`Bson::Binary` with a
    /// `content-type: application/x-protobuf` header) to the topic of `P`.
    pub async fn publish<P: EchoEvent + Message>(&self, params: &P) -> Result<PublishedEvent, Error> {
        let pulse = self.pulse()?;
        let binary = Binary { subtype: BinarySubtype::Generic, bytes: params.encode_to_vec() };
        pulse
            .publish_with_headers(P::TOPIC, doc! {"params": Bson::Binary(binary)}, Some(protobuf::event_headers()))
            .await
            .internal()
    }

    /// Explicit Protobuf alias for [`Self::publish`].
    pub async fn publish_protobuf<P: EchoEvent + Message>(&self, params: &P) -> Result<PublishedEvent, Error> {
        self.publish(params).await
    }

    /// Publishes `{params}` as BSON for Orionjs-compatible consumers.
    pub async fn publish_bson<P: EchoEvent + Serialize>(&self, params: &P) -> Result<PublishedEvent, Error> {
        self.publish_to(P::TOPIC, params).await
    }

    pub(crate) async fn publish_to(&self, topic: &str, params: impl Serialize) -> Result<PublishedEvent, Error> {
        let pulse = self.pulse()?;
        // As JS publishes them: a `uuid::Uuid` is a string and an `orionrs_mongo::date` a date.
        let params = orionrs_mongo::date::to_bson_with_dates(&params).map_err(|error| Error::internal(error.to_string()))?;
        pulse.publish(topic, doc! {"params": params}).await.internal()
    }

    fn pulse(&self) -> Result<&Pulse, Error> {
        self.pulse
            .get()
            .ok_or_else(|| Error::internal("You must start echoes (with Pulse) to publish events"))
    }
}
