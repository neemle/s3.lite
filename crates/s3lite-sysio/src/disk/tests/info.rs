use super::super::*;

fn sample_info() -> Info {
    Info {
        total: 100,
        free: 40,
        used: 60,
        files: 10,
        ffree: 4,
        fs_type: "EXT4".to_string(),
        major: 8,
        minor: 1,
        name: "sda1".to_string(),
        rotational: Some(true),
        nr_requests: 64,
    }
}

#[test]
fn info_default_is_all_zero() {
    let i = Info::default();
    assert_eq!((i.total, i.free, i.used, i.files, i.ffree, i.major, i.minor, i.nr_requests), (0, 0, 0, 0, 0, 0, 0, 0));
    assert_eq!(i.fs_type, "");
    assert_eq!(i.name, "");
    assert_eq!(i.rotational, None);
}

#[test]
fn info_serializes_with_the_go_field_names() {
    let v = serde_json::to_value(sample_info()).unwrap();
    assert_eq!(
        v,
        serde_json::json!({"Total":100,"Free":40,"Used":60,"Files":10,"Ffree":4,"FSType":"EXT4","Major":8,"Minor":1,
            "Name":"sda1","Rotational":true,"NRRequests":64})
    );
}

#[test]
fn info_round_trips_through_json_text_and_sequences() {
    let i = sample_info();
    let text = serde_json::to_string(&i).unwrap();
    let back: Info = serde_json::from_str(&text).unwrap();
    assert_eq!((back.total, back.free, back.used, back.name.as_str(), back.rotational), (100, 40, 60, "sda1", Some(true)));
    // positional form (what compact formats use): same field order as the struct
    let seq: Info = serde_json::from_str(r#"[1,2,3,4,5,"XFS",6,7,"nvme0n1",null,9]"#).unwrap();
    assert_eq!((seq.total, seq.free, seq.used, seq.files, seq.ffree), (1, 2, 3, 4, 5));
    assert_eq!((seq.fs_type.as_str(), seq.major, seq.minor, seq.name.as_str(), seq.rotational, seq.nr_requests), ("XFS", 6, 7, "nvme0n1", None, 9));
}

#[test]
fn info_rejects_wrong_types_and_missing_fields() {
    assert!(serde_json::from_str::<Info>(r#"{"Total":"x"}"#).is_err());
    assert!(serde_json::from_str::<Info>(r#"{"Free":1}"#).is_err(), "all fields are required");
    assert!(serde_json::from_str::<Info>("[1,2]").is_err());
}

#[test]
fn info_clone_and_debug() {
    let i = sample_info();
    let c = i.clone();
    assert_eq!(c.name, i.name);
    assert_eq!(c.total, i.total);
    let d = format!("{:?}", i);
    assert!(d.starts_with("Info {") && d.contains("fs_type: \"EXT4\""), "{d}");
}

fn sample_stats() -> IOStats {
    IOStats {
        read_i_os: 1,
        read_merges: 2,
        read_sectors: 3,
        read_ticks: 4,
        write_i_os: 5,
        write_merges: 6,
        write_sectors: 7,
        write_ticks: 8,
        current_i_os: 9,
        total_ticks: 10,
        req_ticks: 11,
        discard_i_os: 12,
        discard_merges: 13,
        discard_sectors: 14,
        discard_ticks: 15,
        flush_i_os: 16,
        flush_ticks: 17,
    }
}

#[test]
fn iostats_default_is_zero_and_clone_debug_work() {
    let z = IOStats::default();
    assert_eq!((z.read_i_os, z.total_ticks, z.flush_ticks), (0, 0, 0));
    let s = sample_stats();
    let c = s.clone();
    assert_eq!(c.flush_ticks, 17);
    assert!(format!("{:?}", s).contains("discard_sectors: 14"));
}

#[test]
fn iostats_round_trip_keeps_every_counter() {
    let v = serde_json::to_value(sample_stats()).unwrap();
    let object = v.as_object().unwrap();
    assert_eq!(object.len(), 17);
    for (i, key) in ["ReadIOs", "ReadMerges", "ReadSectors", "ReadTicks", "WriteIOs", "WriteMerges", "WriteSectors", "WriteTicks",
        "CurrentIOs", "TotalTicks", "ReqTicks", "DiscardIOs", "DiscardMerges", "DiscardSectors", "DiscardTicks", "FlushIOs", "FlushTicks"]
        .iter()
        .enumerate()
    {
        assert_eq!(object[*key], serde_json::json!(i + 1), "{key}");
    }
    let back: IOStats = serde_json::from_value(v).unwrap();
    assert_eq!((back.read_i_os, back.current_i_os, back.discard_ticks, back.flush_ticks), (1, 9, 15, 17));
    let seq: IOStats = serde_json::from_str("[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17]").unwrap();
    assert_eq!((seq.read_i_os, seq.req_ticks, seq.flush_ticks), (1, 11, 17));
    assert!(serde_json::from_str::<IOStats>(r#"{"ReadIOs":-1}"#).is_err());
}
