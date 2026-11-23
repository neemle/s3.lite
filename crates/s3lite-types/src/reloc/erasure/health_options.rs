
// HealthOptions takes input options to return specific information
#[derive(Clone, Debug, Default)]
pub struct HealthOptions {
    pub maintenance: bool,
    pub deployment_type: String,
    pub no_logging: bool,
}
