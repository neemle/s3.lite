use crate::cmd::erasure_decode::DecodeRange;
use crate::cmd::erasure_decode::ReadPlan;

// One Decode call: the byte range to serve and the plan of the shard reads.
#[derive(Clone, Copy)]
pub struct DecodeRequest<'a> {
    pub range: DecodeRange,
    pub plan: ReadPlan<'a>,
}
