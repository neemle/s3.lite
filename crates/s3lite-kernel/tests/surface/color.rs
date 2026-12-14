use s3lite_kernel::domain::kernel::color::{bg_red, bold, is_terminal, red, red_bold, turn_off};
use parking_lot::Mutex;

type Painter = fn(&str) -> String;

// TurnOn/TurnOff flip a process-wide switch: tests that touch it run one at a time.
static SWITCH: Mutex<()> = parking_lot::Mutex::new(());

#[test]
fn turn_off_disables_every_helper() {
    let _g = SWITCH.lock();
    turn_off();
    assert!(!is_terminal());
    for f in [bold, red, red_bold, bg_red] {
        assert_eq!(f("body"), "body");
    }
}
