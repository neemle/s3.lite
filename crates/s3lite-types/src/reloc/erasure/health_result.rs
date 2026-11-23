use crate::reloc::erasure::HealthResultESHealth;

// HealthResult returns the current state of the system, also
// additionally with any specific heuristic information which
// was queried
#[derive(Clone, Debug, Default)]
pub struct HealthResult {
    pub healthy: bool,
    pub healthy_read: bool,
    pub healing_drives: i32,
    pub es_health: Vec<HealthResultESHealth>,
    pub write_quorum: i32,
    pub read_quorum: i32,
    pub using_defaults: bool,
}

impl HealthResult {
pub fn string(&self) -> String {
        let mut str = String::new();
        for (i, es) in self.es_health.iter().enumerate() {
            str.push_str("(Pool: ");
            str.push_str(&es.pool_id.to_string());
            str.push_str(" Set: ");
            str.push_str(&es.set_id.to_string());
            str.push_str(" Healthy: ");
            str.push_str(&es.healthy.to_string());
            if i == 0 {
                str.push_str(")");
            } else {
                str.push_str(") | ");
            }
        }
        str
    }
}
