//! PORT OF go-src/cmd/data-scanner.go (1585 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;
#[cfg(test)]
mod gaps_tests;

mod constants;
mod data_info;
mod background_heal_info;
mod scanner_run;
mod cached_folder;
mod folder_scanner;
mod data_folder_scan;
mod prefix_rules;
mod folder_entry;
mod folder_listing;
mod folder_scan;
mod folder_scan_scan_update;
mod abandoned_healer;
mod folder_heal;
mod get_size_fn;

pub(crate) use constants::{
    DATA_SCANNER_COMPACT_AT_CHILDREN, DATA_SCANNER_COMPACT_AT_FOLDERS,
    DATA_SCANNER_COMPACT_LEAST_OBJECT, DATA_SCANNER_SLEEP_PER_FOLDER,
    DATA_USAGE_UPDATE_DIR_CYCLES,
};
pub use data_info::init_data_scanner;
#[cfg(test)]
pub(crate) use data_info::get_cycle_scan_mode;
pub use cached_folder::CachedFolder;
pub use folder_scanner::FolderScanner;
pub(crate) use data_folder_scan::DataFolderScan;
pub use get_size_fn::GetSizeFn;
pub use s3lite_types::reloc::usage_cache::DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS;
pub use s3lite_types::reloc::usage_cache::ReplTargetSizeSummary;
pub use s3lite_types::reloc::usage_cache::SizeSummary;

