//! vendor shim `singleflight` (owner: G4) -- stand-in for golang.org/x/sync/singleflight.
//!
//! `Group::Do` accepts two call shapes (both exist in the ported callers):
//!   1. `group.Do(key, async { .. T .. }).await`            -> `(T, bool)`   (shared flag)
//!      The future is run by the leader; followers wait for the leader and then run their own
//!      future (T is an arbitrary non-Clone value, so it cannot be fanned out). Calls with the same
//!      key are therefore serialised rather than merged.
//!   2. `group.Do(key, || async { Result<Box<dyn Any + Send + Sync>, Error> }).await`
//!                                                          -> `(Option<SfValue>, Option<Error>, bool)`
//!      Real singleflight: followers share the leader's result (value is Arc'd, error is re-created
//!      from its string).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use parking_lot::Mutex as PLMutex;
use std::any::Any;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Notify;

/// A shared (type-erased) successful value or an error string.
#[derive(Clone)]
pub enum SfShared {
    Val(Arc<dyn Any + Send + Sync>),
    Err(String),
}

/// SfValue is the shared `interface{}` result of a call.
#[derive(Clone)]
pub struct SfValue(pub Arc<dyn Any + Send + Sync>);

impl SfValue {
    /// Downcast to a concrete (cloneable) type, mirroring `Box<dyn Any>::downcast`.
    pub fn downcast<T: Any + Clone + Send + Sync>(self) -> std::result::Result<Box<T>, SfValue> {
        match self.0.downcast_ref::<T>() {
            Some(v) => Ok(Box::new(v.clone())),
            None => Err(self),
        }
    }
    pub fn downcast_ref<T: Any>(&self) -> Option<&T> {
        self.0.downcast_ref::<T>()
    }
    pub fn is<T: Any>(&self) -> bool {
        self.0.is::<T>()
    }
}

struct CallState {
    done: bool,
    aborted: bool,
    shared: Option<SfShared>,
    dups: usize,
}

struct Call {
    state: PLMutex<CallState>,
    notify: Notify,
}

#[derive(Default)]
pub struct Group {
    m: PLMutex<HashMap<String, Arc<Call>>>,
}

// Marker types selecting the call shape.
pub struct SfFutMarker;
pub struct SfFnMarker;

pub trait SfArg<M>: Sized {
    type Raw;
    /// What the user future resolves to (converted into `Raw` by `conv` once awaited).
    type Out;
    type Fut: Future<Output = Self::Out>;
    type Ret;
    fn into_fut(self) -> Self::Fut;
    fn conv(out: Self::Out) -> Self::Raw;
    /// Some(shared) if the result can be fanned out to waiting callers.
    fn to_shared(raw: &Self::Raw) -> Option<SfShared>;
    fn from_shared(s: SfShared) -> Option<Self::Raw>;
    fn into_ret(raw: Self::Raw, shared: bool) -> Self::Ret;
}

// Shape 1: a bare future.
impl<F: Future> SfArg<SfFutMarker> for F {
    type Raw = F::Output;
    type Out = F::Output;
    type Fut = F;
    type Ret = (F::Output, bool);
    fn into_fut(self) -> F {
        self
    }
    fn conv(out: Self::Out) -> Self::Raw {
        out
    }
    fn to_shared(_raw: &Self::Raw) -> Option<SfShared> {
        None
    }
    fn from_shared(_s: SfShared) -> Option<Self::Raw> {
        None
    }
    fn into_ret(raw: Self::Raw, shared: bool) -> Self::Ret {
        (raw, shared)
    }
}

/// Boxes a result into the `'static` erased shape `Group::Do` expects. A plain fn keeps the object
/// lifetime fixed at `'static` (an inline `as Box<dyn Any ..>` cast inside an async closure gets an
/// inferred region and breaks Send proofs of the enclosing futures).
pub fn any_ok<T: Any + Send + Sync>(r: std::result::Result<T, Error>) -> std::result::Result<Box<dyn Any + Send + Sync + 'static>, Error> {
    match r {
        Ok(v) => Ok(Box::new(v)),
        Err(e) => Err(e),
    }
}

/// Type-erases the future handed to `Group::Do` (shape 2) into a boxed future with a fixed output type. Callers wrap
/// their `async` block in it (`|| singleflight::boxed(async { any_ok(..) })`) so the anonymous async block type (and
/// its inferred regions) never reaches the generator witness of the enclosing future; otherwise rustc reports
/// "one type is more general than the other" / "Send is not general enough" for the enclosing futures.
pub fn boxed<'a, Fut>(f: Fut) -> std::pin::Pin<Box<dyn Future<Output = std::result::Result<Box<dyn Any + Send + Sync + 'static>, Error>> + Send + 'a>>
where
    Fut: Future<Output = std::result::Result<Box<dyn Any + Send + Sync + 'static>, Error>> + Send + 'a,
{
    Box::pin(f)
}

type AnyBox = Box<dyn Any + Send + Sync>;
type AnyArc = Arc<dyn Any + Send + Sync>;

// Shape 2: closure returning a future of Result<Box<dyn Any>, Error>.
impl<F, Fut> SfArg<SfFnMarker> for F
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = std::result::Result<AnyBox, Error>>,
{
    type Raw = std::result::Result<AnyArc, Error>;
    type Out = std::result::Result<AnyBox, Error>;
    type Fut = Fut;
    type Ret = (Option<SfValue>, Option<Error>, bool);
    fn into_fut(self) -> Fut {
        self()
    }
    fn conv(out: Self::Out) -> Self::Raw {
        match out {
            Ok(b) => Ok(AnyArc::from(b)),
            Err(e) => Err(e),
        }
    }
    fn to_shared(raw: &Self::Raw) -> Option<SfShared> {
        Some(match raw {
            Ok(a) => SfShared::Val(a.clone()),
            Err(e) => SfShared::Err(format!("{:#}", e)),
        })
    }
    fn from_shared(s: SfShared) -> Option<Self::Raw> {
        Some(match s {
            SfShared::Val(a) => Ok(a),
            SfShared::Err(e) => Err(anyhow!("{}", e)),
        })
    }
    fn into_ret(raw: Self::Raw, shared: bool) -> Self::Ret {
        match raw {
            Ok(a) => (Some(SfValue(a)), None, shared),
            Err(e) => (None, Some(e), shared),
        }
    }
}

// Removes the in-flight call and wakes waiters, also when the leader future is dropped.
struct LeaderGuard<'a> {
    g: &'a Group,
    key: String,
    call: Arc<Call>,
    finished: bool,
}

impl<'a> LeaderGuard<'a> {
    fn finish(&mut self, shared: Option<SfShared>) {
        {
            let mut st = self.call.state.lock();
            st.done = true;
            st.shared = shared;
        }
        let mut m = self.g.m.lock();
        if let Some(c) = m.get(&self.key) {
            if Arc::ptr_eq(c, &self.call) {
                m.remove(&self.key);
            }
        }
        drop(m);
        self.finished = true;
        self.call.notify.notify_waiters();
    }
}

impl<'a> Drop for LeaderGuard<'a> {
    fn drop(&mut self) {
        if !self.finished {
            {
                let mut st = self.call.state.lock();
                st.done = true;
                st.aborted = true;
            }
            let mut m = self.g.m.lock();
            if let Some(c) = m.get(&self.key) {
                if Arc::ptr_eq(c, &self.call) {
                    m.remove(&self.key);
                }
            }
            drop(m);
            self.call.notify.notify_waiters();
        }
    }
}

impl Group {
    pub fn new() -> Group {
        Group::default()
    }

    /// Do executes and returns the results of the given function, making sure that only one execution
    /// is in-flight for a given key at a time. See the module docs for the two accepted shapes.
    ///
    /// The returned future is boxed and `Send` by construction: the `Send` proof of the generic state machine
    /// (which holds `A::Fut` / `A::Raw` projections) is discharged here, against the where-clauses, instead of at
    /// every call site. Callers inside higher-ranked closures (e.g. the `for<'a> Fn(&'a mut dyn ResponseWriter, ..)`
    /// HTTP handlers) otherwise fail with "implementation of `Send` is not general enough".
    pub fn Do<'a, M, A, K>(&'a self, key: K, arg: A) -> std::pin::Pin<Box<dyn Future<Output = A::Ret> + Send + 'a>>
    where
        M: 'a,
        A: SfArg<M> + Send + 'a,
        A::Fut: Send + 'a,
        A::Raw: Send + 'a,
        A::Out: Send + 'a,
        A::Ret: Send + 'a,
        K: AsRef<str> + Send + 'a,
    {
        let key: String = key.as_ref().to_string();
        Box::pin(self.do_impl::<M, A>(key, arg))
    }

    async fn do_impl<M, A>(&self, key: String, arg: A) -> A::Ret
    where
        A: SfArg<M>,
    {
        let mut fut = Some(arg.into_fut());
        loop {
            // Join an in-flight call or become the leader.
            let (call, is_leader) = {
                let mut m = self.m.lock();
                let found = m.get(&key).cloned();
                match found {
                    Some(c) => {
                        c.state.lock().dups += 1;
                        (c, false)
                    }
                    None => {
                        let c = Arc::new(Call {
                            state: PLMutex::new(CallState { done: false, aborted: false, shared: None, dups: 0 }),
                            notify: Notify::new(),
                        });
                        m.insert(key.clone(), c.clone());
                        (c, true)
                    }
                }
            };
            if is_leader {
                let c = call.clone();
                let mut guard = LeaderGuard { g: self, key: key.clone(), call: c.clone(), finished: false };
                let raw = A::conv(fut.take().unwrap().await);
                let shared = A::to_shared(&raw);
                let dups = c.state.lock().dups;
                guard.finish(shared);
                return A::into_ret(raw, dups > 0);
            }
            // follower
            loop {
                let notified = call.notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if call.state.lock().done {
                    break;
                }
                notified.await;
            }
            let (aborted, shared) = {
                let st = call.state.lock();
                (st.aborted, st.shared.clone())
            };
            if !aborted {
                if let Some(s) = shared {
                    if let Some(raw) = A::from_shared(s) {
                        return A::into_ret(raw, true);
                    }
                }
            }
            // leader aborted or result not shareable: try again (possibly as the new leader).
        }
    }

    /// Forget tells the singleflight to forget about a key. Future calls to Do for this key will
    /// call the function rather than waiting for an earlier call to complete.
    pub fn Forget<K: AsRef<str>>(&self, key: K) {
        self.m.lock().remove(key.as_ref());
    }

    /// ForgetUnshared is like Forget but only forgets the key if no one else is waiting on it.
    pub fn ForgetUnshared<K: AsRef<str>>(&self, key: K) -> bool {
        let mut m = self.m.lock();
        let rm = match m.get(key.as_ref()) {
            Some(c) => c.state.lock().dups == 0,
            None => return true,
        };
        if rm {
            m.remove(key.as_ref());
        }
        rm
    }
}

/// Result is the result of a DoChan call.
pub struct Result_ {
    pub Val: Option<SfValue>,
    pub Err: Option<Error>,
    pub Shared: bool,
}
