
pub const CHECK_PART_UNKNOWN: i32 = 0;

// Changing the order can cause a data loss
// when running two nodes with incompatible versions
pub const CHECK_PART_SUCCESS: i32 = 1;

pub const CHECK_PART_DISK_NOT_FOUND: i32 = 2;

pub const CHECK_PART_VOLUME_NOT_FOUND: i32 = 3;

pub const CHECK_PART_FILE_NOT_FOUND: i32 = 4;

pub const CHECK_PART_FILE_CORRUPT: i32 = 5;
