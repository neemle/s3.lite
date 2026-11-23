use s3lite_ldap::pkg::go_ldap;

// A control the client cannot send (it is no ControlString): it is skipped.
pub(super) struct Opaque;

impl go_ldap::Control for Opaque {
    fn get_control_type(&self) -> String {
        "9.9.9".into()
    }
}
