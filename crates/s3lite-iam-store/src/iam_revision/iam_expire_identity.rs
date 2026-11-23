
// Natural expiration is distinct from revoking a live credential. An expired
// immutable STS token can be removed; a reusable service-account key retains
// its revision so an older non-expiring credential cannot return.
#[derive(Default, Clone)]
pub struct IamExpireIdentity {}
