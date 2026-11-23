
/// ECDSA private key (Go: *ecdsa.PrivateKey).
#[derive(Clone)]
pub enum EcdsaPrivateKey {
    P256(p256::ecdsa::SigningKey),
    P384(p384::ecdsa::SigningKey),
    P521(p521::ecdsa::SigningKey),
}
