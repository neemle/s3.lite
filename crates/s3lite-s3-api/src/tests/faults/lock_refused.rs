//! The refusal of a conditional write names the request, also when the object layer cannot lock (the condition decides before the
//! lock is needed).
use crate::tests::faults::bucket_failing::{prepare, site};
use crate::tests::faults::start::Start;
use crate::tests::{Req, run};

#[test]
fn the_refusal_of_a_conditional_write_names_the_request_whether_or_not_the_lock_is_there() {
    run(async {
        let site = site().await;
        let gateway = site.gateway;
        let name = gateway.bucket_name("lock-refused");
        prepare(gateway, &name, Start::Versioned).await;
        site.faulty.fail("lock_objects");
        let reply = Req::put(&format!("{name}/obj")).header("if-none-match", "*").body("again").send(gateway).await;
        assert_eq!(reply.error_code(), "PreconditionFailed", "the object exists whether the lock is there or not: {}", reply.shown());
        assert!(reply.element("RequestId").is_some_and(|id| !id.is_empty()), "the refusal names the request: {}", reply.shown());
    });
}
