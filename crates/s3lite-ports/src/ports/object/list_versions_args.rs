
// ListVersionsArgs - arguments of the versions listing.
#[derive(Clone, Copy, Debug)]
pub struct ListVersionsArgs<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub marker: &'a str,
    pub version_marker: &'a str,
    pub delimiter: &'a str,
    pub max_keys: i32,
}
