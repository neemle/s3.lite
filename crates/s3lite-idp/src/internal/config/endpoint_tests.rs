use super::*;
use s3lite_kernel::domain::kernel::roundtrip::HttpResponse;
use std::future::Future;
use std::pin::Pin;

type ResponseFuture = Pin<Box<dyn Future<Output = Result<reqwest::Response>> + Send>>;
type Dispatcher = Arc<dyn Fn(reqwest::Request) -> ResponseFuture + Send + Sync>;

tokio::task_local! {
    static DISPATCH: Dispatcher;
}

pub(super) fn dispatcher() -> Option<Dispatcher> {
    DISPATCH.try_with(Arc::clone).ok()
}

pub(crate) async fn with_http<Dispatch, Reply, Operation>(dispatch: Dispatch, operation: Operation) -> Operation::Output
where
    Dispatch: Fn(reqwest::Request) -> Reply + Send + Sync + 'static,
    Reply: Future<Output = Result<reqwest::Response>> + Send + 'static,
    Operation: Future,
{
    DISPATCH.scope(Arc::new(move |request| Box::pin(dispatch(request))), operation).await
}

pub(crate) fn reply(status: u16, body: impl Into<bytes::Bytes>) -> reqwest::Response {
    let mut response = HttpResponse::new(body.into());
    *response.status_mut() = reqwest::StatusCode::from_u16(status).unwrap();
    response.into()
}

pub(crate) fn interrupted_reply() -> reqwest::Response {
    use std::{io, task::{Context, Poll}};
    use tokio::io::{AsyncRead, ReadBuf};

    struct Interrupted;
    impl AsyncRead for Interrupted {
        fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Err(io::Error::new(io::ErrorKind::ConnectionReset, "response interrupted")))
        }
    }
    let body = reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(Interrupted));
    HttpResponse::new(bytes::Bytes::new()).map(|_| body).into()
}

#[tokio::test]
async fn probes_send_an_empty_json_post_and_pass_the_http_reply_to_the_hook() {
    let url = xnet::parse_httpurl("https://policy.example/probe").unwrap();
    let statuses = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let recorded = statuses.clone();
    let hook: ResponseHook = Arc::new(move |response| recorded.lock().push(response.status().as_u16()));

    for (token, response_hook, transport) in [
        ("probe-token", Some(&hook), Some(reqwest::Client::new())),
        ("", None, None),
    ] {
        let expected = (!token.is_empty()).then_some(token);
        let probe = EndpointProbe { url: &url, auth_token: token, client: transport.as_ref(), response_hook };
        with_http(
            move |request| async move {
                assert_eq!(*request.method(), reqwest::Method::POST);
                assert_eq!(request.url().as_str(), "https://policy.example/probe");
                assert_eq!(request.headers()["content-type"], "application/json");
                assert_eq!(request.headers().get("authorization").map(|value| value.to_str().unwrap()), expected);
                assert!(request.body().unwrap().as_bytes().unwrap().is_empty());
                Ok(reply(503, ""))
            },
            probe.send(),
        ).await.unwrap();
    }

    assert_eq!(*statuses.lock(), [503]);
}

#[tokio::test]
async fn an_invalid_token_header_is_reported_before_dispatching_a_probe() {
    let url = xnet::parse_httpurl("https://policy.example/probe").unwrap();
    let probe = EndpointProbe { url: &url, auth_token: "credential\n", client: None, response_hook: None };

    let error = with_http(|_| async { panic!("a header with a line ending cannot be sent") }, probe.send()).await.unwrap_err();

    assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_builder());
}
