
pub(super) type WriteHandle = std::thread::JoinHandle<std::io::Result<usize>>;
