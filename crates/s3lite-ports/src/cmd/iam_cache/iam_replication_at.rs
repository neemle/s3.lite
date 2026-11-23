use s3lite_time::Timestamp;

/// Context value: the replication time of the IAM item being applied.
#[derive(Clone)]
pub struct IamReplicationAt(pub Timestamp);
