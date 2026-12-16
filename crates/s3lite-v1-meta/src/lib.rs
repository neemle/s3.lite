mod body;
mod format;
mod naming;
mod rules;
mod stored;
mod wire;

pub use format::V1MetadataFormat;
pub use naming::V1Naming;

#[cfg(test)]
mod tests;
