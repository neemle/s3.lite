use s3lite_grid::internal::grid::*;
use s3lite_msgp as msgp;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

// 2023-11-14T22:13:20Z plus 123456789ns: i64 1_700_000_000 = 0x6553f100, u32 123456789 = 0x075bcd15.
pub(super) const T_EXT: &str = "c70c05 000000006553f100 075bcd15";
