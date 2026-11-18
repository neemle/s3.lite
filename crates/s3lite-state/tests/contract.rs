//! Public-API contract of s3lite-state: the service slot, the typed not-initialised error and the state-struct macro.
use s3lite_state::{state_struct, AtomicPointer, NotInitialized, Svc};
use s3lite_testkit::catch_panic;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

trait Greeter: Send + Sync {
    fn greet(&self) -> String;
}

struct Fake(&'static str);

impl Greeter for Fake {
    fn greet(&self) -> String {
        format!("hello from {}", self.0)
    }
}

#[test]
fn an_empty_slot_is_a_typed_error() {
    let slot: Svc<String> = Svc::new();
    assert!(slot.is_none() && !slot.is_some());
    assert!(slot.read().is_none() && slot.as_ref().is_none());
    let error = slot.svc_get().unwrap_err();
    assert!(error.service.contains("String"), "{}", error.service);
    assert!(error.to_string().contains("not initialized"), "{}", error);
    assert_eq!(slot.svc_arc().unwrap_err(), error);
}

#[test]
fn deref_of_an_empty_slot_panics_with_the_typed_payload() {
    let slot: Svc<String> = Svc::new();
    let payload = catch_unwind(AssertUnwindSafe(|| slot.len())).unwrap_err();
    let got = NotInitialized::from_payload(payload.as_ref()).expect("payload is NotInitialized");
    assert!(got.service.contains("String"));
    // the shared panic-path helper sees a non-string payload, not a message
    assert_eq!(catch_panic(|| slot.len()), Err("non-string panic payload".to_string()));
    // an ordinary panic is not mistaken for it
    let other = catch_unwind(|| panic!("boom")).unwrap_err();
    assert_eq!(NotInitialized::from_payload(other.as_ref()), None);
}

#[test]
fn install_replace_and_clear() {
    let slot: Svc<String> = Svc::new();
    *slot.write() = Some(Arc::new("one".to_string()));
    assert_eq!(&*slot, "one");
    assert_eq!(slot.svc_get().unwrap(), "one");
    slot.svc_set(Some(Arc::new("two".to_string())));
    assert_eq!(slot.svc_arc().unwrap().as_str(), "two");
    assert_eq!(slot.clone().as_deref().map(String::as_str), Some("two"));
    *slot.write() = None;
    assert!(slot.is_none());
    assert!(slot.svc_get().is_err());
    slot.svc_set(Some(Arc::new("three".to_string())));
    assert_eq!(&*slot, "three");
}

#[test]
fn defaults_are_empty() {
    assert!(Svc::<String>::default().is_none());
    assert!(AtomicPointer::<String>::default().is_nil());
}

#[test]
fn clearing_an_empty_slot_changes_nothing() {
    let slot: Svc<String> = Svc::new();
    slot.svc_set(None);
    assert!(slot.is_none());
    slot.svc_set(Some(Arc::new("a".to_string())));
    slot.svc_set(Some(Arc::new("a".to_string())));
    assert_eq!(&*slot, "a");
}

#[test]
fn a_borrow_taken_before_a_replacement_stays_valid() {
    let slot = Svc::with(Arc::new("old".to_string()));
    let old: &String = &slot;
    slot.svc_set(Some(Arc::new("new".to_string())));
    slot.svc_set(None);
    assert_eq!(old, "old");
    assert!(slot.is_none());
}

#[test]
fn writing_the_same_value_back_changes_nothing() {
    let v = Arc::new(5_u32);
    let slot = Svc::with(v.clone());
    {
        let mut w = slot.write();
        assert_eq!(**w.as_ref().unwrap(), 5);
        *w = Some(v.clone());
    }
    assert!(Arc::ptr_eq(slot.read().as_ref().unwrap(), &v));
}

#[test]
fn a_trait_object_slot_takes_fakes() {
    let slot: Svc<dyn Greeter> = Svc::new();
    assert!(slot.svc_get().is_err());
    slot.svc_set(Some(Arc::new(Fake("a"))));
    assert_eq!(slot.greet(), "hello from a");
    slot.svc_set(Some(Arc::new(Fake("b"))));
    assert_eq!(slot.svc_get().unwrap().greet(), "hello from b");
    assert!(slot.svc_get().is_ok() && catch_panic(|| slot.greet()).is_ok());
}

#[test]
fn readers_see_whole_values_while_a_writer_replaces() {
    let slot = Arc::new(Svc::with(Arc::new(0_u64)));
    let writer = {
        let slot = slot.clone();
        std::thread::spawn(move || (1..=500_u64).for_each(|i| slot.svc_set(Some(Arc::new(i)))))
    };

    writer.join().unwrap();
    (0..4)
        .map(|_| {
            let slot = slot.clone();
            std::thread::spawn(move || {
                let mut last = 0;
                for _ in 0..2000 {
                    let v = **slot.read().as_ref().unwrap();
                    assert!(v >= last && v <= 500, "{} after {}", v, last);
                    last = v;
                }
            })
        })
        .for_each(|r| r.join().unwrap());
    assert_eq!(**slot.read().as_ref().unwrap(), 500);
}

#[test]
fn atomic_pointer_loads_what_was_stored() {
    let p: AtomicPointer<String> = AtomicPointer::new();
    assert!(p.is_nil());
    let payload = catch_unwind(AssertUnwindSafe(|| p.load())).unwrap_err();
    assert!(NotInitialized::from_payload(payload.as_ref()).is_some());
    p.store("x".to_string());
    assert!(!p.is_nil());
    assert_eq!(p.load().as_str(), "x");
}

state_struct! {
    /// A context with the three shapes the real ones use.
    pub struct Demo {
        /// Initial value 7.
        pub counter: AtomicU64 = AtomicU64::new(7);
        pub flag: AtomicBool = AtomicBool::new(true);
        pub greeter: Svc<dyn Greeter> = Svc::new();
    }
}

static GLOBAL_DEMO: Demo = Demo::new();

#[test]
fn a_context_starts_at_the_initial_values_and_is_const_constructible() {
    assert_eq!(GLOBAL_DEMO.counter.load(Ordering::SeqCst), 7);
    assert!(GLOBAL_DEMO.flag.load(Ordering::SeqCst));
    assert!(GLOBAL_DEMO.greeter.is_none());
    let d = Demo::default();
    assert_eq!(d.counter.load(Ordering::SeqCst), 7);
}

#[test]
fn fresh_contexts_are_independent_partial_states() {
    let a = Demo::new();
    let b = Demo::new();
    a.counter.store(1, Ordering::SeqCst);
    a.greeter.svc_set(Some(Arc::new(Fake("a"))));
    assert_eq!(b.counter.load(Ordering::SeqCst), 7);
    assert!(b.greeter.svc_get().is_err());
    assert_eq!(a.greeter.greet(), "hello from a");
    // a partially built state answers the typed error for what it lacks
    assert_eq!(b.greeter.svc_get().err().map(|e| e.service.contains("Greeter")), Some(true));
}
