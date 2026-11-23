
/// The objects and delete markers that purges of one key removed so far.
#[derive(Clone, Copy, Default)]
pub struct PurgedCounts {
    pub objects: i64,
    pub markers: i64,
}
