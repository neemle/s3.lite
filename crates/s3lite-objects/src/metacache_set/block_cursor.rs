use crate::metacache_set::block_files::BlockFiles;

// Where the stream stands inside the cache blocks of a listing: the files of the loaded block, the block to read next
// and the block the files belong to (-1 when they have to be loaded again).
pub(super) struct BlockCursor {
    pub(super) files: BlockFiles,
    pub(super) part_number: i32,
    pub(super) loaded_part: i32,
}
