
// What a read of the shards needs to know besides the readers: the size of the whole object and which readers to try
// first (`prefer` is empty or has one entry per reader).
#[derive(Clone, Copy)]
pub struct ReadPlan<'a> {
    pub total_length: i64,
    pub prefer: &'a [bool],
}
