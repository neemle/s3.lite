
/// poolMetaCorrupt marks a pool.bin that is present but cannot be used (no data, unknown format or version, not
/// decodable). A read failure of the drives is a different error and is not this one: Init degrades on this one
/// only.
#[derive(Debug)]
pub struct PoolMetaCorrupt(pub String);

impl std::fmt::Display for PoolMetaCorrupt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PoolMetaCorrupt {}
