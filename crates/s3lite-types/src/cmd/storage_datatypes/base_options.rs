use serde::{Deserialize, Serialize};

// BaseOptions represents common options for all Storage API calls
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct BaseOptions {}
