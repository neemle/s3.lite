//! The wire form of the last day statistics of the tiers (the grid call that gathers them from the nodes).
use s3lite_msgp as msgp;
use crate::*;
use s3lite_service_core::cmd::DailyAllTierStats;
use s3lite_service_core::cmd::LastDayTierStats;
use s3lite_types::reloc::usage_cache::TierStats;
use s3lite_time::Timestamp;

fn stats() -> LastDayTierStats {
    let mut stats = LastDayTierStats { updated_at: Timestamp::from_unix(1_700_000_000, 0).unwrap(), ..Default::default() };
    stats.bins[3] = TierStats { total_size: 4096, num_versions: 2, num_objects: 1 };
    stats
}

fn encoded(all: &DailyAllTierStats) -> Vec<u8> {
    all.marshal_msg(Vec::new()).unwrap()
}

#[test]
fn the_stats_of_all_tiers_survive_the_trip() {
    let mut all = DailyAllTierStats::default();
    all.insert("COLD".to_string(), stats());
    let bytes = encoded(&all);
    let mut back = DailyAllTierStats::default();
    back.insert("STALE".to_string(), LastDayTierStats::default());
    assert!(back.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(back.len(), 1, "the map is replaced");
    assert_eq!(back["COLD"].bins[3].total_size, 4096);
    assert_eq!(back["COLD"].updated_at, stats().updated_at);
}

#[test]
fn a_stat_with_an_unknown_field_is_read_past_it() {
    let mut bytes = msgp::append_map_header(Vec::new(), 3);
    bytes = msgp::append_string(bytes, "Extra");
    bytes = msgp::append_int64(bytes, 7);
    let known = stats().marshal_msg(Vec::new()).unwrap();
    bytes.extend_from_slice(&known[1..]);
    let mut back = LastDayTierStats::default();
    assert!(back.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(back.bins[3].num_versions, 2);
}

#[test]
fn a_day_of_the_wrong_length_is_refused() {
    let mut bytes = msgp::append_map_header(Vec::new(), 1);
    bytes = msgp::append_string(bytes, "Bins");
    bytes = msgp::append_array_header(bytes, 23);
    bytes.extend_from_slice(&[0xc0; 23]);
    let mut back = LastDayTierStats::default();
    let error = back.unmarshal_msg(&bytes).unwrap_err();
    assert!(error.to_string().contains("24") && error.to_string().contains("23"), "{error:#}");
}

#[test]
fn damaged_input_is_reported_at_every_level() {
    let mut all = DailyAllTierStats::default();
    all.insert("COLD".to_string(), stats());
    let bytes = encoded(&all);
    for cut in [0, 1, 3, 8, bytes.len() / 2, bytes.len() - 1] {
        let mut back = DailyAllTierStats::default();
        assert!(back.unmarshal_msg(&bytes[..cut]).is_err(), "cut at {cut}");
    }
    let mut stat = LastDayTierStats::default();
    assert!(stat.unmarshal_msg(&[0xc0]).is_err(), "a nil is no map");
    let one_field = msgp::append_map_header(Vec::new(), 1);
    assert!(stat.unmarshal_msg(&one_field).is_err(), "a field without name");
    let broken_time = msgp::append_string(msgp::append_map_header(Vec::new(), 1), "UpdatedAt");
    assert!(stat.unmarshal_msg(&broken_time).is_err());
    let broken_skip = msgp::append_string(msgp::append_map_header(Vec::new(), 1), "Other");
    assert!(stat.unmarshal_msg(&broken_skip).is_err());
}
