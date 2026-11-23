
/// EnvPair represents an environment variable and its value.
#[derive(Debug, Clone, Default)]
pub struct EnvPair {
    pub name: String,
    pub value: String,
}
