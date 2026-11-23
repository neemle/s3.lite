use crate::domain::kernel::bpool;
use std::sync::LazyLock;
use crate::jwt::parser::CryptoHash;
use crate::jwt::parser::SigningMethodHMAC;

pub const BASE64_BUFFER_SIZE: usize = 64 * 1024;

// TODO(port): Go uses package init(); here lazily initialised on first use.
pub static BASE64_BUF_POOL: LazyLock<bpool::Pool<Box<Vec<u8>>>> = LazyLock::new(|| bpool::Pool {
    new: Some(Box::new(|| Box::new(vec![0u8; BASE64_BUFFER_SIZE]))),
    ..Default::default()
});

pub static HMAC_SIGNERS: LazyLock<Vec<SigningMethodHMAC>> = LazyLock::new(|| {
    vec![
        SigningMethodHMAC {
            name: "HS256".to_string(),
            hash: CryptoHash::SHA256,
        },
        SigningMethodHMAC {
            name: "HS384".to_string(),
            hash: CryptoHash::SHA384,
        },
        SigningMethodHMAC {
            name: "HS512".to_string(),
            hash: CryptoHash::SHA512,
        },
    ]
});
