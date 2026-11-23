
/// One message the broker received.
#[derive(Clone, Debug)]
pub(super) struct Published {
    pub(super) exchange: String,
    pub(super) routing_key: String,
    pub(super) body: Vec<u8>,
    /// The raw content header (properties included).
    pub(super) header: Vec<u8>,
}
