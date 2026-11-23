use serde::{Deserialize, Serialize};

// HandlerID is the ID for the handler of a specific type.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Hash, Serialize, Deserialize)]
pub struct HandlerID(pub u8);
