use crate::prelude::*;

/// The outcome of the probe of one endpoint.
pub struct TargetHealth {
    pub endpoint: ::url::Url,
    pub online: bool,
    pub error: Option<Error>,
}
