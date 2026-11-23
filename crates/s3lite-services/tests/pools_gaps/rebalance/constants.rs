use s3lite_services::cmd::RebalStatus;

pub(super) const STARTED: RebalStatus = RebalStatus(1);

pub(super) const COMPLETED: RebalStatus = RebalStatus(2);

pub(super) const STOPPED: RebalStatus = RebalStatus(3);

pub(super) const DAY: u64 = 24 * 3600;
