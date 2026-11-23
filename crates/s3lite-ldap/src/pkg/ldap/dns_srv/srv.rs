
/// SRV - an SRV record (net.SRV).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SRV {
    pub target: String,
    pub port: u16,
    pub priority: u16,
    pub weight: u16,
}
