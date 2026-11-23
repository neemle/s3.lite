
// The object version `xl.meta` is read of: `origbucket` is the bucket the request came for when `bucket` is an
// internal one (empty otherwise), `read_data` also reads the inline data and `healing` marks a read of a heal.
#[derive(Clone, Copy)]
pub struct VersionSource<'a> {
    pub origbucket: &'a str,
    pub bucket: &'a str,
    pub object: &'a str,
    pub version_id: &'a str,
    pub read_data: bool,
    pub healing: bool,
}
