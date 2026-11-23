use s3lite_time::Timestamp;

// objProps represents properties that go beyond a single version
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct ObjProps {
    pub(super) succ_mod_time: Timestamp,
    pub(super) num_versions: i64,
}
