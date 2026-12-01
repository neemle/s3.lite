use super::*;
use s3lite_kernel::pkg::envname::{drop_override, override_var};

#[test]
fn the_endpoint_context_consumes_a_pending_shutdown_signal_and_writes_discovered_ips() {
    use s3lite_kernel::domain::kernel::set::StringSet;

    let app = AppState::new();
    app.life.os_signal_ch.0.try_send(15).unwrap();
    let resolved = ["192.0.2.10", "2001:db8::10"].map(str::to_owned).into_iter().collect::<StringSet>();
    with_endpoint_ctx(&app.life, &app.cells.rt, |ctx| {
        assert!((ctx.os_signal_pending)());
        assert!(!(ctx.os_signal_pending)());
        (ctx.set_domain_i_ps)(resolved.clone());
    });
    assert_eq!(*app.cells.rt.domain_i_ps.read(), resolved);
}

#[test]
fn a_reverse_proxy_is_noted_only_when_the_run_is_a_ci_run_and_a_proxy_is_asked_for() {
    let app = AppState::new();
    let noted = |proxy: Option<&str>, ci_cd: Option<&str>, ci: Option<&str>| {
        override_var("_S3LITE_REVERSE_PROXY", proxy);
        override_var("S3LITE_CI_CD", ci_cd);
        override_var("CI", ci);
        with_endpoint_ctx(&app.life, &app.cells.rt, |ctx| ctx.reverse_proxy_ci)
    };
    assert!(noted(Some("1"), Some("1"), None));
    assert!(noted(Some("1"), None, Some("true")));
    assert!(!noted(Some("1"), None, None), "a proxy outside a ci run is not noted");
    assert!(!noted(None, Some("1"), Some("1")), "no proxy is asked for");
    for name in ["_S3LITE_REVERSE_PROXY", "S3LITE_CI_CD", "CI"] {
        drop_override(name);
    }
}
