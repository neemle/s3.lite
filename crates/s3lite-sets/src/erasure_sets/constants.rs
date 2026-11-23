use crate::prelude::*;
use crate::*;

// defaultMonitorConnectEndpointInterval is the interval to monitor endpoint connections.
// Must be bigger than defaultMonitorNewDiskInterval.
pub const DEFAULT_MONITOR_CONNECT_ENDPOINT_INTERVAL: Duration = Duration::from_secs(DEFAULT_MONITOR_NEW_DISK_INTERVAL.as_secs() + 5);
