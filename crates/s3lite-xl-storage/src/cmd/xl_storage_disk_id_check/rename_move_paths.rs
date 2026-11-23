use s3lite_ports::ports::storage::RenameMove;

// RenameMovePaths lists the four path components of a RenameMove for the health tracker.
pub(crate) trait RenameMovePaths {
    fn paths(&self) -> [&str; 4];
}

impl RenameMovePaths for RenameMove {
    fn paths(&self) -> [&str; 4] {
        [&self.src.volume, &self.src.path, &self.dst.volume, &self.dst.path]
    }
}
