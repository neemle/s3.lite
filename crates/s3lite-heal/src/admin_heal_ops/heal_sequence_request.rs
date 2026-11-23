use s3lite_admin_types as admin_types;

/// What a heal sequence is started for: the bucket and prefix to heal, the client that asked, and how to heal.
pub struct HealSequenceRequest<'a> {
    pub bucket: &'a str,
    pub obj_prefix: &'a str,
    pub client_addr: &'a str,
    pub heal_options: admin_types::HealOpts,
    pub force_start: bool,
}
