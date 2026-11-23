
// encoding/json








// Represents Erasure backend.
pub(crate) const FORMAT_BACKEND_ERASURE: &str = "xl";

// Represents Erasure backend - single drive
pub(crate) const FORMAT_BACKEND_ERASURE_SINGLE: &str = "xl-single";

// formatErasureV1.Erasure.Version - version '1'.
pub(crate) const FORMAT_ERASURE_VERSION_V1: &str = "1";

// formatErasureV2.Erasure.Version - version '2'.
pub(crate) const FORMAT_ERASURE_VERSION_V2: &str = "2";

// formatErasureV3.Erasure.Version - version '3'.
pub(crate) const FORMAT_ERASURE_VERSION_V3: &str = "3";

// Distribution algorithm used, legacy
pub const FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1: &str = "CRCMOD";

// Distributed algorithm used, with N/2 default parity
pub const FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V2: &str = "SIPMOD";

// Distributed algorithm used, with EC:4 default parity
pub const FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3: &str = "SIPMOD+PARITY";

// Offline disk UUID represents an offline disk.
pub const OFFLINE_DISK_UUID: &str = "ffffffff-ffff-ffff-ffff-ffffffffffff";
