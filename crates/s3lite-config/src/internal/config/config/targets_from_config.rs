use std::collections::HashMap;

/// Context value: the target IDs found in the config being validated (see `ParseConfigTargetID`).
#[derive(Debug, Clone)]
pub struct TargetsFromConfig(pub HashMap<String, bool>);
