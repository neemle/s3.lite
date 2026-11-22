
// Multipart meta prefix (moved down into s3lite-types `reloc::misc`: the local drive creates these volumes).
// The system directory and the volume names derived from it are `SysDirs` (kernel `sysdirs`).
pub use s3lite_types::reloc::misc::MPART_META_PREFIX;

// Pad Encrypted+Compressed files to a multiple of this.
pub(crate) const COMP_PAD_ENCRYPTED: usize = 256;
// Disable compressed file indices below this size
pub const COMP_MIN_INDEX_SIZE: i64 = 8 << 20;





// SlashSeparator / SlashSeparatorChar - slash separator (moved down into the kernel for s3lite-rpc-proto).
pub use s3lite_kernel::domain::kernel::objnames::{SLASH_SEPARATOR, SLASH_SEPARATOR_CHAR};

// Object-name helpers (moved down into the kernel `objnames`, W3 relocation R2).
pub use s3lite_kernel::domain::kernel::objnames::{has_suffix, is_valid_object_name, is_valid_object_prefix};

// retainSlash - retains slash from a path (moved down into the kernel `objnames`).
pub use s3lite_kernel::domain::kernel::objnames::retain_slash;


pub use s3lite_kernel::domain::kernel::pathjoin::{has_suffix_byte, path_join};


pub use s3lite_types::reloc::misc::{clean_metadata, remove_standard_storage_class, ROLLBACK_ID_KEY};
pub use s3lite_types::reloc::misc::{must_get_uuid, must_get_uuid_bytes};
