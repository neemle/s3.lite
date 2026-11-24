
/// `v3lockpb.LockResponse` without its header: the key that represents the held lock.
#[derive(Clone, PartialEq, prost::Message)]
pub(super) struct LockResponse {
    #[prost(bytes = "vec", tag = "2")]
    pub(super) key: Vec<u8>,
}
