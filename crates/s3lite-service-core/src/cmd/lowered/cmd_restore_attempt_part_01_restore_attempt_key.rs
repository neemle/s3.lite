//! Items lowered out of `cmd/restore_attempt/part_01_restore_attempt_key` so that the crates form a DAG (services split, phase A).



use s3lite_types::cmd::XlMetaV2ShallowVersion;
// local type revision struct { ver, metaV, count } of readRestoreGeneration
#[derive(Clone)]
pub struct Revision {
    pub ver: XlMetaV2ShallowVersion,
    pub meta_v: u8,
    pub count: usize,
}
