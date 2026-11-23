use crate::pkg::go_ldap::ControlString;

// ------------------------------------------------------------------------------------------------
// Search types
// ------------------------------------------------------------------------------------------------

/// Control - LDAP request/response control marker.
pub trait Control: Send + Sync {
    fn get_control_type(&self) -> String;
    /// The ControlString view of this control (the only kind the client can send).
    fn as_control_string(&self) -> Option<&ControlString> {
        None
    }
}
