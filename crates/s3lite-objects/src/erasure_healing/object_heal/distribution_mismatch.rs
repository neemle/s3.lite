
/// Why a heal pass refuses to go on with the file distribution it found.
pub(super) struct DistributionMismatch<'a> {
    pub(super) source: &'a str,
    pub(super) listing: String,
    pub(super) log_id: &'a str,
}
