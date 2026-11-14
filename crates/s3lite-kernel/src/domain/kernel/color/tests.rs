use super::*;
use parking_lot::Mutex;

type Painter = fn(&str) -> String;

// TurnOn/TurnOff flip a process-wide switch: tests that touch it run one at a time.
static SWITCH: Mutex<()> = parking_lot::const_mutex(());

#[test]
fn paint_if_wraps_text_in_sgr_sequences_only_when_enabled() {
    assert_eq!(paintIf(true, &[31], "x"), "\x1b[31mx\x1b[0m");
    assert_eq!(paintIf(true, &[31, 1], "x"), "\x1b[31;1mx\x1b[0m");
    assert_eq!(paintIf(true, &[], "x"), "\x1b[mx\x1b[0m");
    assert_eq!(paintIf(false, &[31, 1], "x"), "x");
    assert_eq!(paintIf(true, &[1], ""), "\x1b[1m\x1b[0m");
}

#[test]
fn every_helper_paints_with_its_own_attributes() {
    let _g = SWITCH.lock();
    TurnOn();
    // whether colors are really on depends on stdout being a terminal when the process started
    let enabled = *initialIsTerminal && IsTerminal();
    let table: [(Painter, &[u8]); 17] = [
        (Bold, &[Bold_]),
        (RedBold, &[FgRed_, Bold_]),
        (RedBoldf, &[FgRed_, Bold_]),
        (Red, &[FgRed_]),
        (Blue, &[FgBlue]),
        (Yellow, &[FgYellow]),
        (Green, &[FgGreen]),
        (Greenf, &[FgGreen]),
        (GreenBold, &[FgGreen, Bold_]),
        (CyanBold, &[FgCyan, Bold_]),
        (YellowBold, &[FgYellow, Bold_]),
        (BlueBold, &[FgBlue, Bold_]),
        (BgYellow, &[BgYellow_]),
        (Black, &[FgBlack]),
        (FgRed, &[FgRed_]),
        (BgRed, &[BgRed_]),
        (FgWhite, &[FgWhite_]),
    ];
    for (f, attrs) in table {
        assert_eq!(f("body"), paintIf(enabled, attrs, "body"));
    }
}

#[test]
fn turn_off_disables_every_helper_and_turn_on_restores_the_startup_state() {
    let _g = SWITCH.lock();
    TurnOff();
    assert!(!IsTerminal());
    for f in [Bold, Red, RedBold, GreenBold, BgRed] {
        assert_eq!(f("body"), "body");
    }
    TurnOn();
    assert!(IsTerminal());
}

#[test]
fn the_sgr_codes_are_the_ansi_ones() {
    assert_eq!((Bold_, FgBlack, FgRed_, FgGreen, FgYellow, FgBlue, FgCyan, FgWhite_, BgRed_, BgYellow_), (1, 30, 31, 32, 33, 34, 36, 37, 41, 43));
}

#[test]
fn colors_are_off_for_dumb_terminals_no_color_and_pipes() {
    assert!(!noColorAtStartup(Some("xterm-256color"), false, true));
    assert!(!noColorAtStartup(None, false, true));
    assert!(noColorAtStartup(Some("dumb"), false, true));
    assert!(noColorAtStartup(Some("xterm"), true, true));
    assert!(noColorAtStartup(None, false, false));
}
