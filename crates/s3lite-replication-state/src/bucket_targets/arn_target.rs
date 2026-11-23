use crate::*;
use crate::prelude::*;
use s3lite_time::Timestamp;

#[derive(Clone, Default)]
pub struct ArnTarget {
    pub client: Option<Arc<TargetClient>>,
    pub last_refresh: Timestamp,
}
