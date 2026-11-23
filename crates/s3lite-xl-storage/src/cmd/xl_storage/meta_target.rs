
// The target of WriteMetadata: `origvolume` is the optional volume to check for existence first.
pub(crate) struct MetaTarget<'a> {
    pub origvolume: &'a str,
    pub volume: &'a str,
    pub path: &'a str,
}
