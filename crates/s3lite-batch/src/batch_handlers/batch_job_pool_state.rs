use crate::BatchJobOwner;
use std::collections::HashMap;

#[derive(Default)]
pub struct BatchJobPoolState {
    pub job_owners: HashMap<String, BatchJobOwner>,
    pub discovery_done: bool,
}
