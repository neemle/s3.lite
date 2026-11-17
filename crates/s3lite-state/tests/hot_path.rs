//! Hot-path cost of the process state (run by hand, release build, nothing is asserted):
//!   cargo test --release -p s3lite-state --test hot_path -- --ignored --nocapture
//! Compares what a request-path read cost with the old statics against the AppState design:
//!   * the old `Svc` (a parking_lot read lock plus a raw-pointer deref) with the safe lock-free `Svc`;
//!   * a `static AtomicBool` with the same flag as a field of a context struct reached through a handle;
//!   * a `LazyLock<RwLock<String>>` static with the same cell as a field.
use s3lite_state::{state_struct, Svc};
use std::sync::LazyLock;
use parking_lot::RwLock;
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

const N: u64 = 50_000_000;

struct OldSvc<T>(RwLock<Option<Arc<T>>>);

impl<T> OldSvc<T> {
    fn deref(&self) -> &T {
        let g = self.0.read();
        let p: *const T = Arc::as_ptr(g.as_ref().expect("nil global service"));
        drop(g);
        unsafe { &*p }
    }
}

static OLD_SVC: OldSvc<AtomicU64> = OldSvc(RwLock::new(None));
static OLD_FLAG: AtomicBool = AtomicBool::new(false);
static OLD_NAME: LazyLock<RwLock<String>> = LazyLock::new(|| RwLock::new("node-1".to_string()));

state_struct! {
    pub struct Ctx {
        pub flag: AtomicBool = AtomicBool::new(false);
        pub name: LazyLock<RwLock<String>> = LazyLock::new(|| RwLock::new("node-1".to_string()));
        pub svc: Svc<AtomicU64> = Svc::new();
    }
}

struct App {
    ctx: Ctx,
}

static APP: App = App { ctx: Ctx::new() };

fn state() -> &'static App {
    &APP
}

fn per_op(label: &str, f: impl Fn(u64) -> u64) {
    let t = Instant::now();
    let mut acc = 0;
    for i in 0..N {
        acc ^= f(black_box(i));
    }
    black_box(acc);
    println!("{:<44} {:6.2} ns/op", label, t.elapsed().as_nanos() as f64 / N as f64);
}

#[test]
#[ignore]
fn hot_path_cost() {
    *OLD_SVC.0.write() = Some(Arc::new(AtomicU64::new(1)));
    state().ctx.svc.svc_set(Some(Arc::new(AtomicU64::new(1))));
    for round in 0..2 {
        println!("-- round {}", round);
        per_op("old Svc deref (read lock + raw ptr)", |_| OLD_SVC.deref().load(Ordering::Relaxed));
        per_op("new Svc deref (lock-free chain)", |_| state().ctx.svc.load(Ordering::Relaxed));
        per_op("old static AtomicBool load", |_| OLD_FLAG.load(Ordering::Relaxed) as u64);
        per_op("new state().ctx.flag load", |_| state().ctx.flag.load(Ordering::Relaxed) as u64);
        per_op("old LazyLock<RwLock<String>> read().len()", |_| OLD_NAME.read().len() as u64);
        per_op("new state().ctx.name read().len()", |_| state().ctx.name.read().len() as u64);
    }
}
