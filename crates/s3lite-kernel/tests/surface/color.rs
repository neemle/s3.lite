use s3lite_kernel::domain::kernel::color::{bg_red, bg_yellow, black, blue, bold, fg_white, green, is_terminal, red, red_bold, turn_off, yellow, yellow_bold};
use parking_lot::Mutex;

type Painter = fn(&str) -> String;

// TurnOn/TurnOff flip a process-wide switch: tests that touch it run one at a time.
static SWITCH: Mutex<()> = parking_lot::Mutex::new(());

#[test]
fn paint_if_wraps_text_in_sgr_sequences_only_when_enabled() {
    assert_eq!(paint_if(true, &[31], "x"), "\x1b[31mx\x1b[0m");
    assert_eq!(paint_if(true, &[31, 1], "x"), "\x1b[31;1mx\x1b[0m");
    assert_eq!(paint_if(true, &[], "x"), "\x1b[mx\x1b[0m");
    assert_eq!(paint_if(false, &[31, 1], "x"), "x");
    assert_eq!(paint_if(true, &[1], ""), "\x1b[1m\x1b[0m");
}

#[test]
fn every_helper_paints_with_its_own_attributes() {
    let _g = SWITCH.lock();
    // whether colors are really on depends on stdout being a terminal when the process started
    let enabled = is_terminal();
    let table: [(Painter, &[u8]); 11] = [
        (bold, &[BOLD_]),
        (red_bold, &[FG_RED_, BOLD_]),
        (red, &[FG_RED_]),
        (blue, &[FG_BLUE]),
        (yellow, &[FG_YELLOW]),
        (green, &[FG_GREEN]),
        (yellow_bold, &[FG_YELLOW, BOLD_]),
        (bg_yellow, &[BG_YELLOW_]),
        (black, &[FG_BLACK]),
        (bg_red, &[BG_RED_]),
        (fg_white, &[FG_WHITE_]),
    ];
    for (f, attributes) in table {
        assert_eq!(f("body"), paint_if(enabled, attributes, "body"));
    }
}

#[test]
fn turn_off_disables_every_helper() {
    let _g = SWITCH.lock();
    turn_off();
    assert!(!is_terminal());
    for f in [bold, red, red_bold, bg_red] {
        assert_eq!(f("body"), "body");
    }
}

#[test]
fn the_sgr_codes_are_the_ansi_ones() {
    assert_eq!((BOLD_, FG_BLACK, FG_RED_, FG_GREEN, FG_YELLOW, FG_BLUE, FG_WHITE_, BG_RED_, BG_YELLOW_), (1, 30, 31, 32, 33, 34, 37, 41, 43));
}

#[test]
fn colors_are_off_for_dumb_terminals_no_color_and_pipes() {
    assert!(!no_color_at_startup(Some("xterm-256color"), false, true));
    assert!(!no_color_at_startup(None, false, true));
    assert!(no_color_at_startup(Some("dumb"), false, true));
    assert!(no_color_at_startup(Some("xterm"), true, true));
    assert!(no_color_at_startup(None, false, false));
}
