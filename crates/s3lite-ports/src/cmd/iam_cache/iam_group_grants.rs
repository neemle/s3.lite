use s3lite_time::Timestamp;
use std::collections::HashMap;

/// Context value: the member grants a group record is merged with.
#[derive(Default, Clone)]
pub struct IamGroupGrants(pub HashMap<String, Timestamp>);
