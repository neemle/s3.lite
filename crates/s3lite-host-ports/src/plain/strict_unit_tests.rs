use super::{NEXT_U64, ThreadRng};
use s3lite_ports::hubs::runtime::Rng;

#[test]
fn thread_rng_returns_each_value_from_the_calling_threads_generator() {
    fn low_word() -> u64 {
        0
    }

    fn high_word() -> u64 {
        u64::MAX
    }

    struct Restore(fn() -> u64);

    impl Drop for Restore {
        fn drop(&mut self) {
            NEXT_U64.set(self.0);
        }
    }

    let _restore = Restore(NEXT_U64.replace(low_word));
    assert_eq!(Rng::next_u64(&ThreadRng), 0);
    NEXT_U64.set(high_word);
    assert_eq!(Rng::next_u64(&ThreadRng), u64::MAX);
}
