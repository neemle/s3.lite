use crate::{ItemOrErr, ObjectInfo};

pub(super) type ManifestResults = tokio::sync::mpsc::Receiver<ItemOrErr<ObjectInfo>>;
