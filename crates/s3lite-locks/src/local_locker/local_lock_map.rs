use std::collections::HashMap;
use crate::local_locker::lock_requester_info::LockRequesterInfo;

pub type LocalLockMap = HashMap<String, Vec<LockRequesterInfo>>;
