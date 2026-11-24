
/// A publish in flight: where it goes, how big its body is and what arrived of it.
pub(super) struct Pending {
    pub(super) exchange: String,
    pub(super) routing_key: String,
    pub(super) header: Vec<u8>,
    pub(super) size: usize,
    pub(super) body: Vec<u8>,
}
