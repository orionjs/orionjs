//! Event consumption: one Pulse subscription per event echo.

use std::collections::BTreeMap;

use orionrs_pulse::{Pulse, PulseError, SubscribeOptions, Subscription};

use crate::echo::{EventEcho, EventHandler};

pub(crate) async fn subscribe(
    pulse: &Pulse,
    echoes: BTreeMap<String, EventEcho>,
    defaults: &SubscribeOptions,
) -> Result<Vec<Subscription>, PulseError> {
    let mut subscriptions = Vec::new();
    for (topic, echo) in echoes {
        let options = echo.options.apply(defaults);
        let subscription = match echo.handler {
            EventHandler::Single(handler) => {
                pulse.subscribe(topic, options, move |event| handler(event)).await?
            }
            EventHandler::Batch { batch_size, handler } => {
                pulse.subscribe_batch(topic, options, batch_size, move |events| handler(events)).await?
            }
        };
        subscriptions.push(subscription);
    }
    Ok(subscriptions)
}
