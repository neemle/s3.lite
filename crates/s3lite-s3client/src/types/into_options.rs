use crate::types::ClientOptions;

/// Accepts both `Options{..}` and `&Options{..}` (the reference passes `*Options`).
pub trait IntoOptions {
    fn into_options(self) -> ClientOptions;
}
