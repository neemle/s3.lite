//! The figures of the machine the node runs on: the memory and the logical cpu count behind the API limits, the load
//! average and the cpu times of the admin realtime metrics, and the cpu model the update user agent reports. The reads go
//! to the running system (sysinfo and /proc), so every assertion here is an invariant the node itself relies on.
use super::host_stats::{CpuModel, available_memory, cpu_model, cpu_times, load_average, logical_cpus};
use std::collections::HashSet;

#[test]
fn the_machine_reports_memory_it_can_give_to_processes() {
    let available = available_memory().expect("a running Linux reports the memory of the machine");
    assert!(available > 0, "a report of no memory at all is dropped, so what is left is a real number: {available}");
}

#[test]
fn the_process_runs_on_at_least_one_logical_cpu() {
    assert!(logical_cpus() >= 1, "the count of logical cpus is never zero");
}

#[test]
fn the_load_average_carries_the_three_windows_of_the_machine() {
    let load = load_average();
    for value in [load.load1, load.load5, load.load15] {
        assert!(value.is_finite() && value >= 0.0, "a load average is a non-negative finite number of waiting tasks: {value}");
    }
}

#[test]
fn the_cpu_times_of_the_machine_are_seconds_for_the_total_over_all_processors() {
    let times = cpu_times().expect("the node reads the cpu times of /proc/stat on Linux");
    assert_eq!(times.cpu, "cpu-total", "the figures reported are the sum over every processor, not one processor");

    for value in [times.user, times.nice, times.system, times.idle, times.iowait, times.irq, times.softirq, times.steal, times.guest, times.guest_nice] {
        assert!(value >= 0.0, "a cpu state cannot have run for a negative time: {value}");
    }
    let running = times.user + times.nice + times.system + times.idle;
    assert!(running > 0.0, "the ticks of /proc/stat are divided by the ticks per second, so the machine has been running for a while: {running}");
}

/// The blocks of /proc/cpuinfo: one per processor, each holding its "field : value" pairs.
fn cpuinfo_blocks() -> Vec<Vec<(String, String)>> {
    let text = std::fs::read_to_string("/proc/cpuinfo").expect("the node reads its cpuinfo on Linux");
    text.split("\n\n")
        .map(|block| block.lines().filter_map(|line| line.split_once(':')).map(|(name, value)| (name.trim().to_string(), value.trim().to_string())).collect())
        .filter(|fields: &Vec<(String, String)>| !fields.is_empty())
        .collect()
}

/// The value of one field of one processor; "" when the processor does not name it.
fn field(fields: &[(String, String)], name: &str) -> String {
    fields.iter().find(|(field, _)| field == name).map(|(_, value)| value.clone()).unwrap_or_default()
}

/// The field of the model that carries the named cpuinfo field.
fn reported<'a>(model: &'a CpuModel, name: &str) -> &'a str {
    match name {
        "vendor_id" => &model.vendor,
        "cpu family" => &model.family,
        "model" => &model.model,
        "stepping" => &model.stepping,
        "model name" => &model.model_name,
        _ => panic!("{name} is not one of the fields of the model"),
    }
}

#[test]
fn the_cpu_model_counts_the_ids_over_every_processor_and_reads_the_rest_from_the_first_one() {
    let blocks = cpuinfo_blocks();
    assert!(!blocks.is_empty(), "a machine that runs the node names at least one processor");

    let model = cpu_model().expect("the node reads the cpu model of its cpuinfo on Linux");
    let distinct = |name: &str| blocks.iter().map(|fields| field(fields, name)).collect::<HashSet<_>>().len();
    assert_eq!(model.total_cpus, distinct("physical id"), "the cpu count of the model is the number of distinct physical ids over every processor");
    assert_eq!(model.total_cores, distinct("core id"), "the core count of the model is the number of distinct core ids over every processor");
    assert!(model.total_cpus >= 1 && model.total_cores >= 1, "every processor contributes one value to each of the two counts");
    assert!(model.total_cpus <= logical_cpus() && model.total_cores <= logical_cpus(), "a socket and a core hold at least one logical cpu each");

    for name in ["vendor_id", "cpu family", "model", "stepping", "model name"] {
        if blocks.iter().all(|fields| field(fields, name) == field(&blocks[0], name)) {
            assert!(reported(&model, name).is_empty(), "{name} is the same on every processor of this machine, and the cpuinfo reader keeps such a shared field out of the entry of a processor, so the entry of the first processor does not carry it: the model reports \"{}\"", reported(&model, name));
        } else {
            assert_eq!(reported(&model, name), field(&blocks[0], name), "{name} is taken from the first processor");
        }
    }
}
