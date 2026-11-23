
// The shape of a new erasure deployment: `set_count` sets of `set_drive_count` drives, tagged with `deployment_id`.
#[derive(Clone, Copy)]
pub struct FormatLayout<'a> {
    pub set_count: usize,
    pub set_drive_count: usize,
    pub deployment_id: &'a str,
}
