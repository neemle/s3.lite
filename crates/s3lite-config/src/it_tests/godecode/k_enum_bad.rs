use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) enum KEnumBad {
    #[default]
    Red,
}
