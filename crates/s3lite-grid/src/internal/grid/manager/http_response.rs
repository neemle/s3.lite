
pub struct HttpResponse {
    pub status: u16,
    pub header: Vec<(String, String)>,
}

impl HttpResponse {
pub fn status(status: u16) -> HttpResponse {
        HttpResponse { status, header: vec![] }
    }
}
