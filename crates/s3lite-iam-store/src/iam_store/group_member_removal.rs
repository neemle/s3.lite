
/// One removal of members from a group: which group, which members, and whether the change is persisted or only
/// applied to the in-memory cache.
pub struct GroupMemberRemoval<'a> {
    pub(super) group: &'a str,
    pub(super) members: &'a [String],
    pub(super) update_cache_only: bool,
}

impl<'a> GroupMemberRemoval<'a> {
    pub fn new(group: &'a str, members: &'a [String], update_cache_only: bool) -> Self {
        Self { group, members, update_cache_only }
    }
}
