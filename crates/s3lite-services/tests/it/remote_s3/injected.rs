
/// A failure the endpoint answers in place of every call of `method` whose path contains the text.
pub(super) struct Injected {
    pub(super) method: &'static str,
    pub(super) path_contains: &'static str,
    /// A query parameter the request must carry, or empty for any request.
    pub(super) query: &'static str,
    pub(super) status: u16,
    pub(super) code: &'static str,
    /// The answer carries the header with which a target tells that it is ready for the replication of a delete marker.
    pub(super) ready: bool,
    /// What the answer says of the failure.
    pub(super) message: &'static str,
}
