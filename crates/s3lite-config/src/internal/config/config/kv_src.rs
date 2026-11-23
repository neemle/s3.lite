use crate::internal::config::config::ValueSource;

/// KVSrc represents a configuration parameter key and value along with the
/// source of the value.
#[derive(Debug, Clone, Default)]
pub struct KVSrc {
    pub key: String,
    pub value: String,
    pub src: ValueSource,
}
