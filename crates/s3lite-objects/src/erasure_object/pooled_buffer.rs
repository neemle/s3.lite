
pub(super) type PooledBuffer = scopeguard::ScopeGuard<Vec<u8>, Box<dyn FnOnce(Vec<u8>) + Send>>;
