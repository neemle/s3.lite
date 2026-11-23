use crate::scripted_http::Req;
use crate::scripted_http::Resp;

pub(crate) type Handler = dyn Fn(&Req) -> Resp + Send + Sync + 'static;
