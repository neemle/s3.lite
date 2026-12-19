mod body;
mod drive;
mod delete;
mod format;
mod naming;
mod oldest;
mod rules;
mod stored;
mod wire;
mod write;

pub use drive::{drive_format, drive_naming};
pub use format::V1MetadataFormat;
pub use naming::V1Naming;

#[cfg(test)]
mod tests;
