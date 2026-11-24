use crate::it_tests::storage_calls::call_log::CallLog;

// What the far drive saw of each metadata call.
pub(super) struct MetadataLogs {
    pub(super) write: CallLog<(String, String, String, String)>,
    pub(super) update: CallLog<(String, String)>,
    pub(super) delete: CallLog<(String, String, bool)>,
    pub(super) rename: CallLog<(String, String, String, String)>,
    pub(super) part: CallLog<(String, String, Vec<u8>, String)>,
    pub(super) write_all: CallLog<(String, String, Vec<u8>)>,
    pub(super) delete_file: CallLog<(String, String, bool)>,
}
