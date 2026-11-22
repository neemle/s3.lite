//! IAM ports (DOS-101): what the request path, the admin API, the peer handlers and site replication need from the IAM
//! system, in traits of at most five methods. `IamHub` is the aggregate the process state stores.
#![warn(unused_must_use)]

mod accounts;
mod groups;
mod lifecycle;
mod lookup;
mod notify;
mod policies;
mod records;
mod reload;
mod settings;

pub use accounts::*;
pub use groups::*;
pub use lifecycle::*;
pub use lookup::*;
pub use notify::*;
pub use policies::*;
pub use records::*;
pub use reload::*;
pub use settings::*;

/// Everything the IAM system offers, as one object the process state can hold; consumers upcast it to the narrow trait
/// they need (`Arc<dyn IamHub>` coerces to `Arc<dyn RequestAuthorizer>` and so on).
pub trait IamHub:
    RequestAuthorizer
    + CredentialLookup
    + IamSecretKeys
    + UserAdministration
    + LdapDirectory
    + ServiceAccountAdministration
    + TemporaryCredentials
    + GroupAdministration
    + PolicyAdministration
    + PolicyAssignment
    + PolicyEntityQueries
    + IamPeerReload
    + IamGroupReload
    + IamLifecycle
    + IamChangeNotifier
    + IdentityProviderSettings
    + IamRefreshStatistics
    + IamRevocationRecords
    + IamRecordSnapshots
    + Send
    + Sync
{
}

impl<T> IamHub for T where
    T: RequestAuthorizer
        + CredentialLookup
        + IamSecretKeys
        + UserAdministration
        + LdapDirectory
        + ServiceAccountAdministration
        + TemporaryCredentials
        + GroupAdministration
        + PolicyAdministration
        + PolicyAssignment
        + PolicyEntityQueries
        + IamPeerReload
        + IamGroupReload
        + IamLifecycle
        + IamChangeNotifier
        + IdentityProviderSettings
        + IamRefreshStatistics
        + IamRevocationRecords
        + IamRecordSnapshots
        + Send
        + Sync
{
}
