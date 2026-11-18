use super::*;
use crate::tests::TempDir;

const ELEVEN: &str = "1 2 3 4 5 6 7 8 9 10 11";

#[test]
fn the_eleven_guaranteed_counters_are_parsed_in_order() {
    let stats = IOStats::parse(ELEVEN).unwrap();
    let counters = [
        stats.read_i_os,
        stats.read_merges,
        stats.read_sectors,
        stats.read_ticks,
        stats.write_i_os,
        stats.write_merges,
        stats.write_sectors,
        stats.write_ticks,
        stats.current_i_os,
        stats.total_ticks,
        stats.req_ticks,
    ];
    assert_eq!(counters, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    assert_eq!((stats.discard_i_os, stats.discard_ticks, stats.flush_i_os, stats.flush_ticks), (0, 0, 0, 0));
}

#[test]
fn the_discard_counters_follow_when_the_kernel_publishes_them() {
    let stats = IOStats::parse("1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17").unwrap();
    assert_eq!((stats.discard_i_os, stats.discard_merges, stats.discard_sectors, stats.discard_ticks), (12, 13, 14, 15));
    assert_eq!((stats.flush_i_os, stats.flush_ticks), (0, 0), "the flush counters are not read");
    let partial = IOStats::parse("1 2 3 4 5 6 7 8 9 10 11 12 13 14").unwrap();
    assert_eq!(partial.discard_i_os, 0, "fewer than four discard counters count as none");
}

#[test]
fn a_short_or_non_numeric_line_is_an_error() {
    let short = IOStats::parse("1 2 3 4 5 6 7 8 9 10").unwrap_err().to_string();
    assert!(short.contains("found invalid format") && short.contains("10 counters"), "{short}");
    assert!(IOStats::parse("").is_err());
    assert!(IOStats::parse("1 2 3 4 5 6 7 8 9 10 eleven").is_err());
    assert!(IOStats::parse("1 2 3 4 5 6 7 8 9 10 -11").is_err());
}

#[test]
fn only_the_first_line_of_the_file_counts() {
    let directory = TempDir::new("iostats-file");
    let path = directory.write("stat", &format!("  {ELEVEN}\nnot a number\n"));
    assert_eq!(IOStats::read(&path).unwrap().req_ticks, 11);
    let empty = directory.write("empty", "");
    assert!(IOStats::read(&empty).is_err(), "an empty file has no counters");
    assert_eq!(IOStats::read(&directory.join("absent")).unwrap_err().downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn an_unknown_device_has_no_stats() {
    let error = get_drive_stats(u32::MAX, u32::MAX).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn stats_are_cloneable_and_printable() {
    let stats = IOStats { read_i_os: 5, ..IOStats::default() };
    assert_eq!(stats.clone().read_i_os, 5);
    assert!(format!("{stats:?}").contains("read_i_os: 5"));
}
