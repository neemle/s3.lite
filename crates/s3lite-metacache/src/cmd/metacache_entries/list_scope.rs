use crate::host::MetacacheHost;

// ListScope is what a delimiter listing of `metaCacheEntriesSorted` is about: the bucket, the prefix and delimiter of the
// request, and the host that knows the bucket's versioning.
#[derive(Clone, Copy)]
pub struct ListScope<'a> {
    pub host: &'a dyn MetacacheHost,
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub delimiter: &'a str,
}
