use s3lite_ldap::pkg::ldapv3;

// A control the client cannot send (it is no ControlString): it is skipped.
pub(super) struct Opaque;

impl ldapv3::Control for Opaque {
    fn get_control_type(&self) -> String {
        "9.9.9".into()
    }
}
