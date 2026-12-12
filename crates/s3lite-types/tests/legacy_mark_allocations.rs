//! Looking for the legacy reset mark of an object that has none builds nothing on the native profile: the lookup runs for every
//! object a reset scan reads. (The counting allocator counts the allocations of the thread that asks.)
use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_types::reloc::legacy_reset_status::legacy_reset_status;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashMap;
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

fn allocations_of<R>(work: impl FnOnce() -> R) -> (R, usize) {
    ALLOCATIONS.with(|count| count.set(Some(0)));
    let result = work();
    (result, ALLOCATIONS.with(|count| count.replace(None).unwrap()))
}

#[test]
fn a_miss_on_the_native_profile_allocates_nothing() {
    let native = Vendor::default();
    let objects = [HashMap::new(), HashMap::from([("etag".to_string(), "x".to_string())]), HashMap::from([("X-Older-Replication-Reset-Status".to_string(), "other".to_string())])];
    for user_defined in &objects {
        let (found, allocations) = allocations_of(|| black_box(legacy_reset_status(black_box(&native), black_box(user_defined))).map(String::len));
        assert_eq!((found, allocations), (None, 0));
    }
    let marked = HashMap::from([("X-S3lite-Replication-Reset-Status".to_string(), "2024;a".to_string())]);
    let (found, allocations) = allocations_of(|| black_box(legacy_reset_status(black_box(&native), black_box(&marked))).map(String::len));
    assert_eq!((found, allocations), (Some("2024;a".len()), 0), "a hit builds nothing either");
}
