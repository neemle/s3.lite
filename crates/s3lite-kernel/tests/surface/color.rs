//! The colour helpers where stdout is no terminal, as in every captured run: the text comes back as it is, before and
//! after the process-wide switch is turned off.
use s3lite_kernel::domain::kernel::color::{
    bg_red, bg_yellow, black, blue, bold, fg_white, green, is_terminal, red, red_bold, turn_off, yellow, yellow_bold,
};

type Painter = fn(&str) -> String;

const EVERY_PAINTER: [Painter; 11] = [bold, red_bold, red, blue, yellow, green, yellow_bold, bg_yellow, black, bg_red, fg_white];

#[test]
fn no_helper_adds_escapes_to_captured_output() {
    for paint in EVERY_PAINTER {
        assert_eq!(paint("body"), "body");
    }

    turn_off();

    assert!(!is_terminal());
    for paint in EVERY_PAINTER {
        assert_eq!(paint("body"), "body");
    }
}
