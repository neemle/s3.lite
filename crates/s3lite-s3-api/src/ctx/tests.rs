use super::*;
use std::any::Any;

fn request_with(extensions: http::Extensions) -> S3Request<()> {
    S3Request {
        input: (),
        method: http::Method::GET,
        uri: http::Uri::from_static("/"),
        headers: http::HeaderMap::new(),
        extensions,
        credentials: None,
        region: None,
        service: None,
        trailing_headers: None,
    }
}

fn missing_service(request: &S3Request<()>) -> NotInitialized {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Cx::of(request).state as *const AppState as usize));
    let payload: Box<dyn Any + Send> = outcome.expect_err("an operation needs the context of the access hook and an object layer");
    NotInitialized::from_payload(payload.as_ref()).expect("the panic names the service that is missing")
}

#[test]
fn an_operation_without_the_hook_or_without_an_object_layer_is_a_service_that_is_not_installed() {
    let without_hook = missing_service(&request_with(http::Extensions::new()));
    assert!(without_hook.service.ends_with("Prepared"), "{without_hook}");

    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let head = head_of(&http::Method::GET, &http::Uri::from_static("/"), &http::HeaderMap::new(), &ConnMeta::detached());
    let ctx = new_ctx(HostPorts::of(state), HostPorts::of(state), "GetObject", ("bucket", "key"), &head, None);
    let mut extensions = http::Extensions::new();
    extensions.insert(Prepared { ctx, head: Arc::new(head), state, host: HostPorts::of(state) });
    let without_objects = missing_service(&request_with(extensions));
    assert!(without_objects.service.contains("ObjectLayer"), "{without_objects}");
}
