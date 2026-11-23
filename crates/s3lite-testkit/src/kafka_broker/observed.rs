use crate::kafka_broker::ProducedMessage;

#[derive(Default)]
pub(super) struct Observed {
    pub(super) produced: Vec<ProducedMessage>,
    pub(super) mechanisms: Vec<String>,
}
