
// ListObjectsV2Args - arguments of the V2 listing.
#[derive(Clone, Copy, Debug)]
pub struct ListObjectsV2Args<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub continuation_token: &'a str,
    pub delimiter: &'a str,
    pub max_keys: i32,
    pub fetch_owner: bool,
    pub start_after: &'a str,
}
