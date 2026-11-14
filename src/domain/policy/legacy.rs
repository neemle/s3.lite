//! Names of the earlier (hand written) port that differ from the Go names; kept so callers do not change.
use super::*;

/// KMSAllActions - AllKMSActions.
pub const KMSAllActions: AdminAction = AllKMSActions;
/// AssumeRoleWithLDAPIdentityAction - AssumeRoleLDAPIdentityAction.
pub const AssumeRoleWithLDAPIdentityAction: Action = AssumeRoleLDAPIdentityAction;
/// AssumeRoleWithCertificateAction - AssumeRoleWithClientCertificateAction.
pub const AssumeRoleWithCertificateAction: Action = AssumeRoleWithClientCertificateAction;
