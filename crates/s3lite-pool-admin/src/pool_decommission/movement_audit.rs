
// An audit entry of one call of a data movement.
#[derive(Clone, Copy)]
pub struct MovementAudit<'a> {
    pub api_name: &'a str,
    pub bucket: &'a str,
    pub object: &'a str,
    pub version_id: &'a str,
}
