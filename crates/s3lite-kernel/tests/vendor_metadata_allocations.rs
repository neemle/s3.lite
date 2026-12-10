//! Asking whether a metadata key would change builds no key: the scan of a map asks it for every key, and the key is built
//! once, where it is inserted. (The counting allocator counts the allocations of the thread that asks.)
use s3lite_kernel::domain::kernel::{metaprefix::MetaPrefix, vendor::{self, Vendor}};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

thread_local! {
    static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
}

struct CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| {
            if let Some(value) = count.get() {
                count.set(Some(value + 1));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// The allocations `work` makes.
fn allocations_of<R>(work: impl FnOnce() -> R) -> (R, usize) {
    ALLOCATIONS.with(|count| count.set(Some(0)));
    let result = work();
    (result, ALLOCATIONS.with(|count| count.replace(None).unwrap()))
}

#[test]
fn checking_whether_a_key_changes_allocates_nothing() {
    let prefix = MetaPrefix::upstream_of(&Vendor::new("minio").unwrap());
    vendor::active(); // the profile of the process is read at boot, not by the first key
    let keys = ["x-s3lite-meta-city", "X-S3lite-Meta-City", "x-s3lite-internal-actual-size", "X-S3lite-Internal-Actual-Size", "x-amz-meta-plain", "content-type", "x-s3lite-meta-Z\u{fc}rich"];
    for key in keys {
        let (changes, allocations) = allocations_of(|| black_box(prefix.changes(black_box(key))));
        assert_eq!(allocations, 0, "{key}: checking a prefix allocated a translated key");
        assert_eq!(changes, key.starts_with("x-s3lite") || key.starts_with("X-S3lite"), "{key}");
    }
    let (_, allocations) = allocations_of(|| black_box(prefix.to_stored(black_box("x-s3lite-meta-city")).into_owned()));
    assert!(allocations >= 1, "the counter sees the key that is built where it is wanted");
}
