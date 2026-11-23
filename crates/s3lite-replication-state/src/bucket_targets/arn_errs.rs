
/// arnErrs represents number of errors seen for a ARN and if update is in progress
/// to refresh remote targets from bucket metadata.
#[derive(Clone, Default)]
pub struct ArnErrs {
    pub count: i64,
    pub update_in_progress: bool,
}
