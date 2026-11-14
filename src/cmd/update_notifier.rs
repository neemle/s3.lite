//! PORT OF go-src/cmd/update-notifier.go (103 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of MinIO Object Storage stack
// (GNU AGPLv3, see original source header)

// "fmt", "runtime", "strings", "time"
// "github.com/cheggaaa/pb"
// humanize "github.com/dustin/go-humanize"
// "github.com/minio/minio/internal/color"
use crate::internal::color;
use crate::vendor::humanize;
use crate::vendor::pb;

// prepareUpdateMessage - prepares the update message, only if a
// newer version is available.
pub fn prepareUpdateMessage(downloadURL: &str, older: Duration) -> String {
    // older <= 0 : std Duration is unsigned, so only zero is covered
    if downloadURL == "" || older.is_zero() {
        return String::new();
    }

    // Compute friendly duration string to indicate time
    // difference between newer and current release.
    let t = crate::domain::kernel::gotime::Time::default(); // time.Time{}
    let newerThan = humanize::RelTime(*t, *(t + chrono::Duration::from_std(older).unwrap_or_default()), "before the latest release", "");

    if globalServerCtxt.read().JSON {
        return format!("You are running an older version of Silo released {}, update: {}", newerThan, downloadURL);
    }

    // Return the nicely colored and formatted update message.
    colorizeUpdateMessage(downloadURL, &newerThan)
}

// colorizeUpdateMessage - inspired from Yeoman project npm package https://github.com/yeoman/update-notifier
pub fn colorizeUpdateMessage(updateString: &str, newerThan: &str) -> String {
    let msgLine1Fmt = |a: &str| format!(" You are running an older version of Silo released {} ", a);
    let msgLine2Fmt = |a: &str| format!(" Update: {} ", a);

    // Calculate length *without* color coding: with ANSI terminal
    // color characters, the result is incorrect.
    let line1Length = msgLine1Fmt(newerThan).len();
    let line2Length = msgLine2Fmt(updateString).len();

    // Populate lines with color coding.
    let line1InColor = msgLine1Fmt(&color::YellowBold(newerThan));
    let line2InColor = msgLine2Fmt(&color::CyanBold(updateString));

    // calculate the rectangular box size.
    let maxContentWidth = std::cmp::max(line1Length, line2Length);

    // termWidth is set to a default one to use when we are
    // not able to calculate terminal width via OS syscalls
    let mut termWidth: usize = 25;
    if let Ok(width) = pb::GetTerminalWidth() {
        termWidth = width as usize;
    }

    // Box cannot be printed if terminal width is small than maxContentWidth
    if maxContentWidth > termWidth {
        return "\n".to_string() + &line1InColor + "\n" + &line2InColor + "\n\n";
    }

    let mut topLeftChar = "┏";
    let mut topRightChar = "┓";
    let mut bottomLeftChar = "┗";
    let mut bottomRightChar = "┛";
    let mut horizBarChar = "━";
    let mut vertBarChar = "┃";
    // on windows terminal turn off unicode characters.
    if std::env::consts::OS == globalWindowsOSName {
        topLeftChar = "+";
        topRightChar = "+";
        bottomLeftChar = "+";
        bottomRightChar = "+";
        horizBarChar = "-";
        vertBarChar = "|";
    }

    let lines: Vec<String> = vec![
        color::YellowBold(&(topLeftChar.to_string() + &horizBarChar.repeat(maxContentWidth) + topRightChar)),
        color::YellowBold(vertBarChar) + &line1InColor + &" ".repeat(maxContentWidth - line1Length) + &color::YellowBold(vertBarChar),
        color::YellowBold(vertBarChar) + &line2InColor + &" ".repeat(maxContentWidth - line2Length) + &color::YellowBold(vertBarChar),
        color::YellowBold(&(bottomLeftChar.to_string() + &horizBarChar.repeat(maxContentWidth) + bottomRightChar)),
    ];
    "\n".to_string() + &lines.join("\n") + "\n"
}
