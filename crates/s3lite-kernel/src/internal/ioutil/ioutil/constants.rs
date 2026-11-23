use std::sync::LazyLock;
use std::sync::atomic::AtomicI64;
use crate::internal::ioutil::ioutil::new_aligned_byte_pool;
use crate::internal::ioutil::ioutil::AlignedBytePool;

// Block sizes constant.
pub const SMALL_BLOCK: usize = 32 * 1024;

// Default r/w block size for smaller objects.
pub const MEDIUM_BLOCK: usize = 128 * 1024;

// Default r/w block size for medium sized objects.
pub const LARGE_BLOCK: usize = 1 * 1024 * 1024;

// aligned sync.Pool's
pub static O_DIRECT_POOL_LARGE: LazyLock<AlignedBytePool> = LazyLock::new(|| new_aligned_byte_pool(LARGE_BLOCK));

pub static O_DIRECT_POOL_MEDIUM: LazyLock<AlignedBytePool> = LazyLock::new(|| new_aligned_byte_pool(MEDIUM_BLOCK));

pub static O_DIRECT_POOL_SMALL: LazyLock<AlignedBytePool> = LazyLock::new(|| new_aligned_byte_pool(SMALL_BLOCK));

// maxDeadlineWorkPanicStacks caps how many full stack traces WithDeadline will
// write to stderr over the process lifetime. See the recover in WithDeadline.
pub const MAX_DEADLINE_WORK_PANIC_STACKS: i64 = 10;

pub static DEADLINE_WORK_PANICS: AtomicI64 = AtomicI64::new(0);

// DirectioAlignSize - DirectIO alignment needs to be 4K.
pub const DIRECTIO_ALIGN_SIZE: usize = 4096;
