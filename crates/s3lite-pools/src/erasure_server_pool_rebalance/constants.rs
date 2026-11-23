use crate::*;

pub const REBAL_NONE: RebalStatus = RebalStatus(0);

pub const REBAL_STARTED: RebalStatus = RebalStatus(1);

pub const REBAL_COMPLETED: RebalStatus = RebalStatus(2);

pub const REBAL_STOPPED: RebalStatus = RebalStatus(3);

pub const REBAL_FAILED: RebalStatus = RebalStatus(4);

pub const REBAL_META_NAME: &str = "rebalance.bin";

pub const REBAL_META_FMT: u16 = 1;

pub const REBAL_META_VER: u16 = 1;
