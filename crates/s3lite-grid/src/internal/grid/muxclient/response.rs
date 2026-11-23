use crate::prelude::Error;

// Response is a response from the server.
pub struct Response {
    pub msg: Option<Vec<u8>>,
    pub err: Option<Error>,
}
