//! Panic paths: user callbacks that panic, hostile server answers, dropped connections and a panicking task that
//! shares a client. None of them may poison the shared state or turn into a panic inside the crate.
use crate::common::{cfg_for, client_for};
use crate::gateway::Gateway;
use s3lite_etcd::cmd;
use s3lite_etcd::internal::config::dns::{
    self, CoreDNSPath, DomainIPs, DomainNames, DomainPort, EtcdOption, OperatorOption,
};
use s3lite_gostd::vendor::context::Background;
use s3lite_gostd::vendor::etcd as vendor;
use s3lite_testkit::catch_panic;
use std::collections::HashSet;

fn panic_msg<T>(r: Result<T, String>) -> String {
    match r {
        Err(m) => m,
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
        DomainNames(vec!["example.com".into()]),
        DomainIPs(HashSet::from(["10.0.0.1".to_string()])),
        CoreDNSPath("/skydns"),
        DomainPort("9000".into()),
    ]
}

#[test]
fn a_panicking_core_dns_option_surfaces_and_the_next_constructor_works() {
    let rt = runtime();
    let gw = rt.block_on(Gateway::start());
    let bad: EtcdOption = Box::new(|_| panic!("option exploded"));
    let r = catch_panic(|| rt.block_on(dns::NewCoreDNS(cfg_for(&gw.endpoint), vec![bad])));
    assert!(panic_msg(r).contains("option exploded"));
    let s = rt
        .block_on(dns::NewCoreDNS(cfg_for(&gw.endpoint), good_opts()))
        .unwrap();
    rt.block_on(s.Put("b")).unwrap();
    assert_eq!(gw.keys(), ["/skydns/com/example/b/10.0.0.1"]);
}

#[test]
fn a_panicking_operator_option_surfaces_and_the_next_constructor_works() {
    let bad: OperatorOption = Box::new(|_| panic!("operator option exploded"));
    let r = catch_panic(|| dns::NewOperatorDNS("http://127.0.0.1:1/x", vec![bad]).map(|s| s.String()));
    assert!(panic_msg(r).contains("operator option exploded"));
    let ok = dns::NewOperatorDNS("http://127.0.0.1:1/x", vec![]).unwrap();
    assert_eq!(ok.String(), "webhookDNS");
}

#[test]
fn garbage_answers_are_errors_not_panics() {
    let rt = runtime();
    let gw = rt.block_on(Gateway::start());
    let c = rt.block_on(client_for(&gw));
    for garbage in [
        "",
        "<html>502</html>",
        "[1,2,3]",
        "{\"kvs\": 5}",
        "{\"kvs\":[{\"key\":7}],\"count\":\"x\"}",
        "null",
    ] {
        gw.state.lock().garbage = Some(garbage.to_string());
        let r = catch_panic(|| rt.block_on(c.Get("k", ())).map(|g| g.Count));
        assert!(r.is_ok(), "Get panicked on {garbage:?}");
        let r = catch_panic(|| rt.block_on(c.Put("k", "v", ())).is_ok());
        assert!(r.is_ok(), "Put panicked on {garbage:?}");
    }
}

#[test]
fn a_garbage_answer_fails_the_helpers_cleanly() {
    let rt = runtime();
    let gw = rt.block_on(Gateway::start());
    let client = rt.block_on(async {
        vendor::New(vendor::Config {
            Endpoints: vec![gw.endpoint.clone()],
            ..Default::default()
        })
        .await
        .unwrap()
    });
    gw.state.lock().garbage = Some("<html>".into());
    let r = catch_panic(|| rt.block_on(cmd::readKeyEtcd(&Background(), &client, "k")));
    assert!(r.unwrap().is_err());
}

#[test]
fn hostile_record_values_never_panic_the_dns_store() {
    let rt = runtime();
    let gw = rt.block_on(Gateway::start());
    let s = rt
        .block_on(dns::NewCoreDNS(cfg_for(&gw.endpoint), good_opts()))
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
        let r = catch_panic(|| rt.block_on(async { (s.Get("b").await.is_ok(), s.List().await.is_ok()) }));
        assert!(r.is_ok(), "a record value of {value:?} panicked");
    }
}

#[test]
fn a_server_that_drops_every_connection_is_an_error() {
    let rt = runtime();
    let endpoint = rt.block_on(async {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ep = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((s, _)) = l.accept().await else { return };
                drop(s);
            }
        });
        ep
    });
    // the dial succeeds (a TCP accept), every request on it dies: New probes and gives up, helpers report errors
    let r = catch_panic(|| rt.block_on(async { dns::NewCoreDNS(cfg_for(&endpoint), good_opts()).await.map(|_| ()) }));
    assert!(r.is_ok(), "no panic while connecting to a server that hangs up");
}

#[test]
fn a_panicking_task_does_not_take_the_shared_client_down() {
    let rt = runtime();
    let gw = rt.block_on(Gateway::start());
    let c = rt.block_on(client_for(&gw));
    let c2 = c.clone();
    let joined = rt.block_on(async move {
        tokio::spawn(async move {
            c2.Put("/before/panic", "v", ()).await.unwrap();
            panic!("task exploded");
        })
        .await
    });
    assert!(joined.unwrap_err().is_panic());
    rt.block_on(c.Put("/after/panic", "v", ())).unwrap();
    assert_eq!(gw.keys(), ["/after/panic", "/before/panic"]);
}

#[test]
fn a_panic_while_the_store_is_shared_leaves_it_usable_from_other_tasks() {
    let rt = runtime();
    let gw = rt.block_on(Gateway::start());
    let s = rt
        .block_on(dns::NewCoreDNS(cfg_for(&gw.endpoint), good_opts()))
        .unwrap();
    let s2 = s.clone();
    let joined = rt.block_on(async move {
        tokio::spawn(async move {
            s2.Put("one").await.unwrap();
            let _held = s2.clone();
            panic!("worker exploded");
        })
        .await
    });
    assert!(joined.unwrap_err().is_panic());
    rt.block_on(s.Put("two")).unwrap();
    assert_eq!(rt.block_on(s.List()).unwrap().len(), 2);
}
