
// ListObjectsArgs - arguments of the V1 listing.
#[derive(Clone, Copy, Debug)]
pub struct ListObjectsArgs<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub marker: &'a str,
    pub delimiter: &'a str,
    pub max_keys: i32,
}
