use crate::pkg::certs::CertPool;

impl From<CertPool> for Vec<Vec<u8>> {
    fn from(pool: CertPool) -> Vec<Vec<u8>> {
        pool.0
    }
}
