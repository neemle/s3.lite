use crate::cmd::xl_storage_format_v1::ErasureInfo;
use crate::reloc::erasure::ERASURE_ALGORITHM;
use crate::reloc::misc::BLOCK_SIZE_V2;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_datatypes::RenameDataHandlerParams;
use crate::cmd::storage_datatypes::RenameDataInlineHandlerParams;

pub(crate) fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

// newFileInfo - initializes new FileInfo, allocates a fresh erasure info. The drives hold the shards in order: the
// disk format that numbers the shards of an object by its name sets the distribution of a version it writes.
pub fn new_file_info(_object: &str, data_blocks: isize, parity_blocks: isize) -> FileInfo {
    let mut file_info = FileInfo::default();
    file_info.erasure = ErasureInfo {
        algorithm: ERASURE_ALGORITHM.to_string(),
        data_blocks: data_blocks as usize,
        parity_blocks: parity_blocks as usize,
        block_size: BLOCK_SIZE_V2,
        distribution: (1..=(data_blocks + parity_blocks).max(0) as usize).collect(),
        ..Default::default()
    };
    file_info
}

pub fn new_rename_data_inline_handler_params() -> Box<RenameDataInlineHandlerParams> {
    let buffer = crate::cmd::byte_pool::get_byte_buffer_cap(32 + (16 << 10));
    let mut file_info = FileInfo::default();
    file_info.data = Some(buffer[..0].to_vec());
    Box::new(RenameDataInlineHandlerParams {
        rename_data_handler_params: RenameDataHandlerParams { fi: file_info, ..Default::default() },
    })
}
