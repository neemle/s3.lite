
// *nats.Conn
#[cfg(feature = "nats")]
pub(crate) type NatsJetStream = async_nats::jetstream::Context;
