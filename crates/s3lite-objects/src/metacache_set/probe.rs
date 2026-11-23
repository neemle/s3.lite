
// What a probe of one drive found for a block: the block, no block there (the drive says the file or its volume is not found),
// or another failure (a drive that is faulty, offline or busy says nothing about the block).
#[derive(PartialEq)]
pub(super) enum Probe {
    Found,
    Missing,
    Failed,
}
