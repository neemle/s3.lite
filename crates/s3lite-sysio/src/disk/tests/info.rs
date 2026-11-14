use super::super::*;

fn sample_info() -> Info {
    Info {
        Total: 100,
        Free: 40,
        Used: 60,
        Files: 10,
        Ffree: 4,
        FSType: "EXT4".to_string(),
        Major: 8,
        Minor: 1,
        Name: "sda1".to_string(),
        Rotational: Some(true),
        NRRequests: 64,
    }
}

#[test]
fn info_default_is_all_zero() {
    let i = Info::default();
    assert_eq!((i.Total, i.Free, i.Used, i.Files, i.Ffree, i.Major, i.Minor, i.NRRequests), (0, 0, 0, 0, 0, 0, 0, 0));
    assert_eq!(i.FSType, "");
    assert_eq!(i.Name, "");
    assert_eq!(i.Rotational, None);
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
    assert_eq!((back.Total, back.Free, back.Used, back.Name.as_str(), back.Rotational), (100, 40, 60, "sda1", Some(true)));
    // positional form (what compact formats use): same field order as the struct
    let seq: Info = serde_json::from_str(r#"[1,2,3,4,5,"XFS",6,7,"nvme0n1",null,9]"#).unwrap();
    assert_eq!((seq.Total, seq.Free, seq.Used, seq.Files, seq.Ffree), (1, 2, 3, 4, 5));
    assert_eq!((seq.FSType.as_str(), seq.Major, seq.Minor, seq.Name.as_str(), seq.Rotational, seq.NRRequests), ("XFS", 6, 7, "nvme0n1", None, 9));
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
    assert_eq!(c.Name, i.Name);
    assert_eq!(c.Total, i.Total);
    let d = format!("{:?}", i);
    assert!(d.starts_with("Info {") && d.contains("FSType: \"EXT4\""), "{d}");
}

fn sample_stats() -> IOStats {
    IOStats {
        ReadIOs: 1,
        ReadMerges: 2,
        ReadSectors: 3,
        ReadTicks: 4,
        WriteIOs: 5,
        WriteMerges: 6,
        WriteSectors: 7,
        WriteTicks: 8,
        CurrentIOs: 9,
        TotalTicks: 10,
        ReqTicks: 11,
        DiscardIOs: 12,
        DiscardMerges: 13,
        DiscardSectors: 14,
        DiscardTicks: 15,
        FlushIOs: 16,
        FlushTicks: 17,
    }
}

#[test]
fn iostats_default_is_zero_and_clone_debug_work() {
    let z = IOStats::default();
    assert_eq!((z.ReadIOs, z.TotalTicks, z.FlushTicks), (0, 0, 0));
    let s = sample_stats();
    let c = s.clone();
    assert_eq!(c.FlushTicks, 17);
    assert!(format!("{:?}", s).contains("DiscardSectors: 14"));
}

#[test]
fn iostats_round_trip_keeps_every_counter() {
    let v = serde_json::to_value(sample_stats()).unwrap();
    let obj = v.as_object().unwrap();
    assert_eq!(obj.len(), 17);
    for (i, key) in ["ReadIOs", "ReadMerges", "ReadSectors", "ReadTicks", "WriteIOs", "WriteMerges", "WriteSectors", "WriteTicks",
        "CurrentIOs", "TotalTicks", "ReqTicks", "DiscardIOs", "DiscardMerges", "DiscardSectors", "DiscardTicks", "FlushIOs", "FlushTicks"]
        .iter()
        .enumerate()
    {
        assert_eq!(obj[*key], serde_json::json!(i + 1), "{key}");
    }
    let back: IOStats = serde_json::from_value(v).unwrap();
    assert_eq!((back.ReadIOs, back.CurrentIOs, back.DiscardTicks, back.FlushTicks), (1, 9, 15, 17));
    let seq: IOStats = serde_json::from_str("[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17]").unwrap();
    assert_eq!((seq.ReadIOs, seq.ReqTicks, seq.FlushTicks), (1, 11, 17));
    assert!(serde_json::from_str::<IOStats>(r#"{"ReadIOs":-1}"#).is_err());
}
