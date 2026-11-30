//! The figures of the machine the node runs on: the memory and the logical cpu count behind the API limits, the load
//! average and the cpu times of the admin realtime metrics, and the cpu model the update user agent reports. The reads go
//! to the running system (sysinfo and /proc), so every assertion here is an invariant the node itself relies on.
use super::host_stats::{CpuModel, available_memory, cpu_model, cpu_model_at, cpu_model_of, cpu_times, load_average, logical_cpus};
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
        assert_eq!(reported(&model, name), field(&blocks[0], name), "{name} is the value the first processor of the cpuinfo names, whether the processors share it or not");
    }
}

#[test]
fn an_unmounted_procfs_leaves_cpu_model_telemetry_unavailable() {
    let directory = std::env::temp_dir().join(format!("s3lite-procfs-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let directory = scopeguard::guard(directory, |directory| {
        std::fs::remove_dir(directory).unwrap();
    });

    assert!(cpu_model_at(&directory.join("cpuinfo")).is_none());
}

/// The cpuinfo of the machine the node runs on, copied as it is: the first four of its sixteen processor blocks.
/// The four name the same physical id and two different core ids (they are the two threads of each of two cores),
/// and every other field of the four is the same, which is the shape that makes the reader keep the shared fields
/// with the other processors instead of in the entry of one processor.
const CPUINFO_FOUR_BLOCKS: &str = r#"processor	: 0
vendor_id	: GenuineIntel
cpu family	: 6
model		: 141
model name	: 11th Gen Intel(R) Core(TM) i9-11900H @ 2.50GHz
stepping	: 1
microcode	: 0xffffffff
cpu MHz		: 2495.999
cache size	: 24576 KB
physical id	: 0
siblings	: 16
core id		: 0
cpu cores	: 8
apicid		: 0
initial apicid	: 0
fpu		: yes
fpu_exception	: yes
cpuid level	: 27
wp		: yes
flags		: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 ss ht syscall nx pdpe1gb rdtscp lm constant_tsc arch_perfmon rep_good nopl xtopology tsc_reliable nonstop_tsc cpuid pni pclmulqdq vmx ssse3 fma cx16 pdcm pcid sse4_1 sse4_2 x2apic movbe popcnt tsc_deadline_timer aes xsave avx f16c rdrand hypervisor lahf_lm abm 3dnowprefetch invpcid_single ssbd ibrs ibpb stibp ibrs_enhanced tpr_shadow vnmi ept vpid ept_ad fsgsbase tsc_adjust bmi1 avx2 smep bmi2 erms invpcid avx512f avx512dq rdseed adx smap avx512ifma clflushopt clwb avx512cd sha_ni avx512bw avx512vl xsaveopt xsavec xgetbv1 xsaves avx512vbmi umip avx512_vbmi2 gfni vaes vpclmulqdq avx512_vnni avx512_bitalg avx512_vpopcntdq rdpid movdiri movdir64b fsrm avx512_vp2intersect md_clear flush_l1d arch_capabilities
vmx flags	: vnmi invvpid ept_x_only ept_ad ept_1gb tsc_offset vtpr ept vpid unrestricted_guest ept_mode_based_exec tsc_scaling
bugs		: spectre_v1 spectre_v2 spec_store_bypass swapgs retbleed eibrs_pbrsb gds bhi
bogomips	: 4991.99
clflush size	: 64
cache_alignment	: 64
address sizes	: 39 bits physical, 48 bits virtual
power management:

processor	: 1
vendor_id	: GenuineIntel
cpu family	: 6
model		: 141
model name	: 11th Gen Intel(R) Core(TM) i9-11900H @ 2.50GHz
stepping	: 1
microcode	: 0xffffffff
cpu MHz		: 2495.999
cache size	: 24576 KB
physical id	: 0
siblings	: 16
core id		: 0
cpu cores	: 8
apicid		: 1
initial apicid	: 1
fpu		: yes
fpu_exception	: yes
cpuid level	: 27
wp		: yes
flags		: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 ss ht syscall nx pdpe1gb rdtscp lm constant_tsc arch_perfmon rep_good nopl xtopology tsc_reliable nonstop_tsc cpuid pni pclmulqdq vmx ssse3 fma cx16 pdcm pcid sse4_1 sse4_2 x2apic movbe popcnt tsc_deadline_timer aes xsave avx f16c rdrand hypervisor lahf_lm abm 3dnowprefetch invpcid_single ssbd ibrs ibpb stibp ibrs_enhanced tpr_shadow vnmi ept vpid ept_ad fsgsbase tsc_adjust bmi1 avx2 smep bmi2 erms invpcid avx512f avx512dq rdseed adx smap avx512ifma clflushopt clwb avx512cd sha_ni avx512bw avx512vl xsaveopt xsavec xgetbv1 xsaves avx512vbmi umip avx512_vbmi2 gfni vaes vpclmulqdq avx512_vnni avx512_bitalg avx512_vpopcntdq rdpid movdiri movdir64b fsrm avx512_vp2intersect md_clear flush_l1d arch_capabilities
vmx flags	: vnmi invvpid ept_x_only ept_ad ept_1gb tsc_offset vtpr ept vpid unrestricted_guest ept_mode_based_exec tsc_scaling
bugs		: spectre_v1 spectre_v2 spec_store_bypass swapgs retbleed eibrs_pbrsb gds bhi
bogomips	: 4991.99
clflush size	: 64
cache_alignment	: 64
address sizes	: 39 bits physical, 48 bits virtual
power management:

processor	: 2
vendor_id	: GenuineIntel
cpu family	: 6
model		: 141
model name	: 11th Gen Intel(R) Core(TM) i9-11900H @ 2.50GHz
stepping	: 1
microcode	: 0xffffffff
cpu MHz		: 2495.999
cache size	: 24576 KB
physical id	: 0
siblings	: 16
core id		: 1
cpu cores	: 8
apicid		: 2
initial apicid	: 2
fpu		: yes
fpu_exception	: yes
cpuid level	: 27
wp		: yes
flags		: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 ss ht syscall nx pdpe1gb rdtscp lm constant_tsc arch_perfmon rep_good nopl xtopology tsc_reliable nonstop_tsc cpuid pni pclmulqdq vmx ssse3 fma cx16 pdcm pcid sse4_1 sse4_2 x2apic movbe popcnt tsc_deadline_timer aes xsave avx f16c rdrand hypervisor lahf_lm abm 3dnowprefetch invpcid_single ssbd ibrs ibpb stibp ibrs_enhanced tpr_shadow vnmi ept vpid ept_ad fsgsbase tsc_adjust bmi1 avx2 smep bmi2 erms invpcid avx512f avx512dq rdseed adx smap avx512ifma clflushopt clwb avx512cd sha_ni avx512bw avx512vl xsaveopt xsavec xgetbv1 xsaves avx512vbmi umip avx512_vbmi2 gfni vaes vpclmulqdq avx512_vnni avx512_bitalg avx512_vpopcntdq rdpid movdiri movdir64b fsrm avx512_vp2intersect md_clear flush_l1d arch_capabilities
vmx flags	: vnmi invvpid ept_x_only ept_ad ept_1gb tsc_offset vtpr ept vpid unrestricted_guest ept_mode_based_exec tsc_scaling
bugs		: spectre_v1 spectre_v2 spec_store_bypass swapgs retbleed eibrs_pbrsb gds bhi
bogomips	: 4991.99
clflush size	: 64
cache_alignment	: 64
address sizes	: 39 bits physical, 48 bits virtual
power management:

processor	: 3
vendor_id	: GenuineIntel
cpu family	: 6
model		: 141
model name	: 11th Gen Intel(R) Core(TM) i9-11900H @ 2.50GHz
stepping	: 1
microcode	: 0xffffffff
cpu MHz		: 2495.999
cache size	: 24576 KB
physical id	: 0
siblings	: 16
core id		: 1
cpu cores	: 8
apicid		: 3
initial apicid	: 3
fpu		: yes
fpu_exception	: yes
cpuid level	: 27
wp		: yes
flags		: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 ss ht syscall nx pdpe1gb rdtscp lm constant_tsc arch_perfmon rep_good nopl xtopology tsc_reliable nonstop_tsc cpuid pni pclmulqdq vmx ssse3 fma cx16 pdcm pcid sse4_1 sse4_2 x2apic movbe popcnt tsc_deadline_timer aes xsave avx f16c rdrand hypervisor lahf_lm abm 3dnowprefetch invpcid_single ssbd ibrs ibpb stibp ibrs_enhanced tpr_shadow vnmi ept vpid ept_ad fsgsbase tsc_adjust bmi1 avx2 smep bmi2 erms invpcid avx512f avx512dq rdseed adx smap avx512ifma clflushopt clwb avx512cd sha_ni avx512bw avx512vl xsaveopt xsavec xgetbv1 xsaves avx512vbmi umip avx512_vbmi2 gfni vaes vpclmulqdq avx512_vnni avx512_bitalg avx512_vpopcntdq rdpid movdiri movdir64b fsrm avx512_vp2intersect md_clear flush_l1d arch_capabilities
vmx flags	: vnmi invvpid ept_x_only ept_ad ept_1gb tsc_offset vtpr ept vpid unrestricted_guest ept_mode_based_exec tsc_scaling
bugs		: spectre_v1 spectre_v2 spec_store_bypass swapgs retbleed eibrs_pbrsb gds bhi
bogomips	: 4991.99
clflush size	: 64
cache_alignment	: 64
address sizes	: 39 bits physical, 48 bits virtual
power management:
"#;

#[test]
fn the_cpu_model_reads_the_fields_every_processor_shares() {
    use procfs::FromRead as _;

    let info = procfs::CpuInfo::from_read(std::io::Cursor::new(CPUINFO_FOUR_BLOCKS.as_bytes())).expect("the reader parses the cpuinfo of a real machine");
    assert_eq!(info.cpus.len(), 4, "the fixture names four logical processors");

    let model = cpu_model_of(&info).expect("a cpuinfo that names a processor names a model");
    assert_eq!(model.model_name, "11th Gen Intel(R) Core(TM) i9-11900H @ 2.50GHz", "the name of the cpu is the model name the processors share");
    assert_eq!(model.vendor, "GenuineIntel");
    assert_eq!(model.family, "6");
    assert_eq!(model.model, "141");
    assert_eq!(model.stepping, "1");
    assert_eq!(model.total_cpus, 1, "the four threads name one physical id, so the machine has one socket");
    assert_eq!(model.total_cores, 2, "the four threads name two core ids, so the machine has two cores of two threads each");
}
