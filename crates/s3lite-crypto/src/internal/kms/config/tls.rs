#[derive(Clone)]
pub struct Certificate {
    pub certificate: Vec<Vec<u8>>,
    pub private_key: Vec<u8>,
}
