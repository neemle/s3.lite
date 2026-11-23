use crate::prelude::*;
use crate::*;

// A byte window of an object; a negative length reads up to the end.
#[derive(Clone, Copy)]
pub struct ReadWindow {
    pub start_offset: i64,
    pub length: i64,
}

impl ReadWindow {
// Reply back invalid range if the input offset and length fall out of range.
    pub(super) fn resolve(self, file_info: &FileInfo) -> Result<Self> {
        let length = if self.length < 0 { file_info.size - self.start_offset } else { self.length };
        let window = ReadWindow { start_offset: self.start_offset, length };
        if window.start_offset > file_info.size || window.start_offset + window.length > file_info.size {
            return Err(window.invalid_range(file_info));
        }
        Ok(window)
    }

fn invalid_range(&self, file_info: &FileInfo) -> Error {
        InvalidRange { offset_begin: self.start_offset, offset_end: self.length, resource_size: file_info.size }.into()
    }

// The last byte of the window (the first byte for an empty window).
    pub(super) fn end_offset(&self) -> i64 {
        self.start_offset + (self.length - 1).max(0)
    }

// The part index and the offset inside that part of an object offset.
    pub(super) fn part_at(&self, file_info: &FileInfo, offset: i64) -> Result<(usize, i64)> {
        file_info.object_to_part_offset(&GLOBAL_CONTEXT, offset).map_err(|_| self.invalid_range(file_info))
    }
}
