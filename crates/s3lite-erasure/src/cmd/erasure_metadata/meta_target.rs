
// Where the `xl.meta` of an object is written to the disks of a set and how many writes must succeed.
#[derive(Clone, Copy)]
pub struct MetaTarget<'a> {
    pub origbucket: &'a str,
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub quorum: i64,
}
