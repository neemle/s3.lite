//! The queue directories under the compatibility profile, in a process of its own: named as the original server names them.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_notify::internal::event::target::store_dir;
use vendor_fixture::{expect, install_compat};

#[test]
fn a_queue_directory_has_the_name_the_original_server_gave_it() {
    install_compat();
    let prefix = expect("ident.notify.STORE_PREFIX");
    for kind in ["amqp", "elasticsearch", "kafka", "mqtt", "mysql", "nats", "nsq", "postgresql", "redis", "webhook"] {
        assert_eq!(store_dir("/queue", kind, "1"), std::path::Path::new("/queue").join(format!("{prefix}-{kind}-1")));
    }
}
