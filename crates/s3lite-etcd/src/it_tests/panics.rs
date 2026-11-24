//! Panic paths: user callbacks that panic, hostile server answers, dropped connections and a panicking task that
//! shares a client. None of them may poison the shared state or turn into a panic inside the crate.
use crate::it_tests::common::{cfg_for, core_dns};
use crate::it_tests::gateway::Gateway;
use crate::internal::config::dns::{
    self, core_dns_path, domain_i_ps, domain_names, domain_port, EtcdOption, OperatorOption,
};
use s3lite_testkit::catch_panic;
use std::collections::HashSet;

fn panic_msg<T>(result: Result<T, String>) -> String {
    match result {
        Err(error) => error,
        Ok(_) => panic!("the call did not panic"),
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn good_opts() -> Vec<EtcdOption> {
    vec![
        domain_names(vec!["example.com".into()]),
        domain_i_ps(HashSet::from(["10.0.0.1".to_string()])),
        core_dns_path("/skydns"),
        domain_port("9000".into()),
    ]
}

#[test]
fn a_panicking_core_dns_option_surfaces_and_the_next_constructor_works() {
    let rt = runtime();
    let gw = rt.block_on(Gateway::start());
    let bad: EtcdOption = Box::new(|_| panic!("option exploded"));
    let panic_result = catch_panic(|| rt.block_on(core_dns(&gw, vec![bad])));
    assert!(panic_msg(panic_result).contains("option exploded"));
    let block_on = rt
        .block_on(core_dns(&gw, good_opts()))
        .unwrap();
    rt.block_on(block_on.put("b")).unwrap();
    assert_eq!(gw.keys(), ["/skydns/com/example/b/10.0.0.1"]);
}

#[test]
fn a_panicking_operator_option_surfaces_and_the_next_constructor_works() {
    let bad: OperatorOption = Box::new(|_| panic!("operator option exploded"));
    let panic_result = catch_panic(|| dns::new_operator_dns("http://127.0.0.1:1/x", vec![bad]).map(|operator| operator.string()));
    assert!(panic_msg(panic_result).contains("operator option exploded"));
    let ok = dns::new_operator_dns("http://127.0.0.1:1/x", vec![]).unwrap();
    assert_eq!(ok.string(), "webhookDNS");
}

#[test]
fn hostile_record_values_never_panic_the_dns_store() {
    let rt = runtime();
    let gw = rt.block_on(Gateway::start());
    let block_on = rt
        .block_on(core_dns(&gw, good_opts()))
        .unwrap();
    for value in [
        "",
        "null",
        "[]",
        "\"x\"",
        "{\"port\":\"abc\"}",
        "{\"host\":5}",
        "\u{0}\u{1}\u{2}",
        "{\"creationDate\":\"yesterday\"}",
    ] {
        gw.put("/skydns/com/example/b/10.0.0.1", value);
        let panic_result = catch_panic(|| rt.block_on(async { (block_on.get_value("b").await.is_ok(), block_on.list_all().await.is_ok()) }));
        assert!(panic_result.is_ok(), "a record value of {value:?} panicked");
    }
}

async fn drop_every_connection(tcp_listener: tokio::net::TcpListener) {
    loop {
        let Ok((stream, _)) = tcp_listener.accept().await else { return };
        drop(stream);
    }
}

async fn start_hangup_server() -> String {
    let tcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ep = format!("http://{}", tcp_listener.local_addr().unwrap());
    tokio::spawn(drop_every_connection(tcp_listener));
    ep
}

#[test]
fn a_server_that_drops_every_connection_is_an_error() {
    let rt = runtime();
    let endpoint = rt.block_on(start_hangup_server());
    // the dial succeeds (a TCP accept), every request on it dies: New probes and gives up, helpers report errors
    let panic_result = catch_panic(|| rt.block_on(async { dns::new_core_dns(cfg_for(&endpoint), good_opts()).await.map(|_| ()) }));
    assert!(panic_result.is_ok(), "no panic while connecting to a server that hangs up");
}

#[test]
fn a_panicking_task_does_not_take_the_shared_client_down() {
    let rt = runtime();
    let gw = rt.block_on(Gateway::start());
    let client = gw.client("");
    let c2 = client.clone();
    let joined = rt.block_on(async move {
        tokio::spawn(async move {
            c2.put("/before/panic", b"v", None).await.unwrap();
            panic!("task exploded");
        })
        .await
    });
    assert!(joined.unwrap_err().is_panic());
    rt.block_on(client.put("/after/panic", b"v", None)).unwrap();
    assert_eq!(gw.keys(), ["/after/panic", "/before/panic"]);
}

#[test]
fn a_panic_while_the_store_is_shared_leaves_it_usable_from_other_tasks() {
    let rt = runtime();
    let gw = rt.block_on(Gateway::start());
    let block_on = rt
        .block_on(core_dns(&gw, good_opts()))
        .unwrap();
    let s2 = block_on.clone();
    let joined = rt.block_on(async move {
        tokio::spawn(async move {
            s2.put("one").await.unwrap();
            let _held = s2.clone();
            panic!("worker exploded");
        })
        .await
    });
    assert!(joined.unwrap_err().is_panic());
    rt.block_on(block_on.put("two")).unwrap();
    assert_eq!(rt.block_on(block_on.list_all()).unwrap().len(), 2);
}
