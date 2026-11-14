//! vendor shim `sort` (owner: G1) -- Go's `sort` package.
//!
//! No caller exists yet; the closure-based `Slice*` take element references (`less(&a, &b)`) instead of
//! indices because Rust cannot hand an index-based closure the slice that is being permuted.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::cmp::Ordering;

/// sort.Interface
pub trait Interface {
    fn Len(&self) -> usize;
    fn Less(&self, i: usize, j: usize) -> bool;
    fn Swap(&mut self, i: usize, j: usize);
}

/// sort.IntSlice
pub struct IntSlice<'a>(pub &'a mut [i64]);
/// sort.StringSlice
pub struct StringSlice<'a>(pub &'a mut [String]);
/// sort.Float64Slice
pub struct Float64Slice<'a>(pub &'a mut [f64]);

impl Interface for IntSlice<'_> {
    fn Len(&self) -> usize { self.0.len() }
    fn Less(&self, i: usize, j: usize) -> bool { self.0[i] < self.0[j] }
    fn Swap(&mut self, i: usize, j: usize) { self.0.swap(i, j) }
}
impl Interface for StringSlice<'_> {
    fn Len(&self) -> usize { self.0.len() }
    fn Less(&self, i: usize, j: usize) -> bool { self.0[i] < self.0[j] }
    fn Swap(&mut self, i: usize, j: usize) { self.0.swap(i, j) }
}
impl Interface for Float64Slice<'_> {
    fn Len(&self) -> usize { self.0.len() }
    fn Less(&self, i: usize, j: usize) -> bool { self.0[i] < self.0[j] || (self.0[i].is_nan() && !self.0[j].is_nan()) }
    fn Swap(&mut self, i: usize, j: usize) { self.0.swap(i, j) }
}

/// sort.Reverse
pub struct reverse<'a>(pub &'a mut dyn Interface);

pub fn Reverse(data: &mut dyn Interface) -> reverse<'_> {
    reverse(data)
}

impl Interface for reverse<'_> {
    fn Len(&self) -> usize { self.0.Len() }
    fn Less(&self, i: usize, j: usize) -> bool { self.0.Less(j, i) }
    fn Swap(&mut self, i: usize, j: usize) { self.0.Swap(i, j) }
}

fn sift_down(data: &mut dyn Interface, mut lo: usize, hi: usize, first: usize) {
    let mut root = lo;
    loop {
        let mut child = 2 * root + 1;
        if child >= hi {
            return;
        }
        if child + 1 < hi && data.Less(first + child, first + child + 1) {
            child += 1;
        }
        if !data.Less(first + root, first + child) {
            return;
        }
        data.Swap(first + root, first + child);
        root = child;
    }
}

/// sort.Sort (heapsort over the Interface; not stable)
pub fn Sort(data: &mut dyn Interface) {
    let n = data.Len();
    if n < 2 {
        return;
    }
    let mut i = (n - 1) / 2;
    loop {
        sift_down(data, i, n, 0);
        if i == 0 {
            break;
        }
        i -= 1;
    }
    let mut i = n - 1;
    while i > 0 {
        data.Swap(0, i);
        sift_down(data, 0, i, 0);
        i -= 1;
    }
}

/// sort.Stable (insertion sort; O(n^2) swaps)
pub fn Stable(data: &mut dyn Interface) {
    let n = data.Len();
    for i in 1..n {
        let mut j = i;
        while j > 0 && data.Less(j, j - 1) {
            data.Swap(j, j - 1);
            j -= 1;
        }
    }
}

/// sort.IsSorted
pub fn IsSorted(data: &dyn Interface) -> bool {
    let n = data.Len();
    for i in (1..n).rev() {
        if data.Less(i, i - 1) {
            return false;
        }
    }
    true
}

/// sort.Ints
pub fn Ints<T: Ord>(x: &mut [T]) {
    x.sort();
}

/// sort.Strings
pub fn Strings<T: Ord>(x: &mut [T]) {
    x.sort();
}

/// sort.Float64s (NaNs first, as in Go)
pub fn Float64s(x: &mut [f64]) {
    x.sort_by(|a, b| match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        _ => a.partial_cmp(b).unwrap(),
    });
}

pub fn IntsAreSorted<T: Ord>(x: &[T]) -> bool {
    x.windows(2).all(|w| w[0] <= w[1])
}
pub fn StringsAreSorted<T: Ord>(x: &[T]) -> bool {
    IntsAreSorted(x)
}
pub fn Float64sAreSorted(x: &[f64]) -> bool {
    x.windows(2).all(|w| !(w[1] < w[0]))
}

/// sort.Slice -- `less(a, b)` compares two elements.
pub fn Slice<T, F: FnMut(&T, &T) -> bool>(x: &mut [T], mut less: F) {
    x.sort_unstable_by(|a, b| {
        if less(a, b) {
            Ordering::Less
        } else if less(b, a) {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    });
}

/// sort.SliceStable
pub fn SliceStable<T, F: FnMut(&T, &T) -> bool>(x: &mut [T], mut less: F) {
    x.sort_by(|a, b| {
        if less(a, b) {
            Ordering::Less
        } else if less(b, a) {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    });
}

/// sort.SliceIsSorted
pub fn SliceIsSorted<T, F: FnMut(&T, &T) -> bool>(x: &[T], mut less: F) -> bool {
    for i in (1..x.len()).rev() {
        if less(&x[i], &x[i - 1]) {
            return false;
        }
    }
    true
}

/// sort.Search: smallest index i in [0, n) with f(i) true (n if none).
pub fn Search<F: FnMut(usize) -> bool>(n: usize, mut f: F) -> usize {
    let (mut i, mut j) = (0usize, n);
    while i < j {
        let h = i + (j - i) / 2;
        if !f(h) {
            i = h + 1;
        } else {
            j = h;
        }
    }
    i
}

/// sort.Find
pub fn Find<F: FnMut(usize) -> i32>(n: usize, mut cmp: F) -> (usize, bool) {
    let (mut i, mut j) = (0usize, n);
    while i < j {
        let h = i + (j - i) / 2;
        if cmp(h) > 0 {
            i = h + 1;
        } else {
            j = h;
        }
    }
    (i, i < n && cmp(i) == 0)
}

pub fn SearchInts(a: &[i64], x: i64) -> usize {
    Search(a.len(), |i| a[i] >= x)
}
pub fn SearchStrings<S: AsRef<str>>(a: &[S], x: &str) -> usize {
    Search(a.len(), |i| a[i].as_ref() >= x)
}
pub fn SearchFloat64s(a: &[f64], x: f64) -> usize {
    Search(a.len(), |i| a[i] >= x)
}
