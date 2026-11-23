use crate::prelude::*;
use crate::*;

// The answers of the disks to one metadata lookup, filled in as they arrive.
pub(super) struct DiskResponses {
    pub(super) raw_file_infos: Vec<RawFileInfo>,
    pub(super) file_infos: Vec<FileInfo>,
    pub(super) errs: Vec<Option<Error>>,
}

impl DiskResponses {
// Every disk is still to answer.
    pub(super) fn pending(disk_count: usize) -> Self {
        DiskResponses {
            raw_file_infos: vec![RawFileInfo::default(); disk_count],
            file_infos: vec![FileInfo::default(); disk_count],
            errs: (0..disk_count).map(|_| Some(anyhow::Error::new(StorageError::DiskOngoingReq))).collect(),
        }
    }

// Stores the answer of one disk; returns whether it is a success.
    pub(super) fn record(&mut self, index: usize, raw_file_info: RawFileInfo, answer: Result<FileInfo>) -> bool {
        self.raw_file_infos[index] = raw_file_info;
        let succeeded = answer.is_ok();
        match answer {
            Ok(file_info) => {
                self.file_infos[index] = file_info;
                self.errs[index] = None;
            }
            Err(error) => {
                self.file_infos[index] = FileInfo::default();
                self.errs[index] = Some(error);
            }
        }
        succeeded
    }
}
