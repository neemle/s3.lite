
#[derive(Debug)]
pub(crate) struct HttpResp {
    pub status: u16,
    pub body: Vec<u8>,
}
