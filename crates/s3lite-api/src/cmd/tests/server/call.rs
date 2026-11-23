
/// One signed call.
pub(crate) struct Call<'a> {
    pub(super) method: &'a str,
    pub(super) path_and_query: &'a str,
    pub(super) body: Vec<u8>,
    pub(super) credentials: (&'a str, &'a str, &'a str),
    pub(super) service: &'a str,
    pub(super) content_type: Option<&'a str>,
}

impl<'a> Call<'a> {
pub fn body(mut self, body: impl Into<Vec<u8>>) -> Call<'a> {
        self.body = body.into();
        self
    }

/// Signs for another service (`sts`) and names the content type of the body.
    pub(crate) fn for_service(mut self, service: &'a str, content_type: &'a str) -> Call<'a> {
        self.service = service;
        self.content_type = Some(content_type);
        self
    }

pub(crate) fn as_user(mut self, access_key: &'a str, secret_key: &'a str) -> Call<'a> {
        self.credentials = (access_key, secret_key, "");
        self
    }

pub(crate) fn with_session_token(mut self, access_key: &'a str, secret_key: &'a str, token: &'a str) -> Call<'a> {
        self.credentials = (access_key, secret_key, token);
        self
    }
}
