use crate::internal::ioutil::IoReadCloser;

/// http.Response
pub struct HttpResponse {
    pub status: String,
    pub status_code: u16,
    pub header: http::HeaderMap,
    pub body: Box<dyn IoReadCloser + Send>,
}
