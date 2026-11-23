
/// Arguments of `Core.ListObjectsV2` (one listing page).
#[derive(Debug, Clone, Copy, Default)]
pub struct ListV2Args<'a> {
    pub prefix: &'a str,
    pub start_after: &'a str,
    pub continuation_token: &'a str,
    pub delimiter: &'a str,
    pub max_keys: i32,
}
