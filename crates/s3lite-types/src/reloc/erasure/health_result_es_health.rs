
// anonymous struct element type of HealthResult.ESHealth
#[derive(Clone, Debug, Default)]
pub struct HealthResultESHealth {
    pub maintenance: bool,
    pub pool_id: i32,
    pub set_id: i32,
    pub healthy: bool,
    pub healthy_read: bool,
    pub healthy_drives: i32,
    pub healing_drives: i32,
    pub read_quorum: i32,
    pub write_quorum: i32,
}
