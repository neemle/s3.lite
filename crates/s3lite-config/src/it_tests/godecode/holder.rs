use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub(super) struct Holder<K> {
    pub(super) version: String,
    pub(super) f: K,
}
