use std::sync::Arc;

// AuthFn should provide an authentication string for the given aud.
pub type AuthFn = Arc<dyn Fn() -> String + Send + Sync>;
