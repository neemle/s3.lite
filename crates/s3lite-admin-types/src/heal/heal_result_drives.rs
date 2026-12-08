use serde::{Deserialize, Serialize};
use crate::heal::HealDriveInfo;

// HealResultDrives holds the before/after drive lists of a HealResultItem. (anonymous struct in the
// reference)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HealResultDrives {
    #[serde(rename = "drives", default)]
    pub drives: Vec<HealDriveInfo>,
}
