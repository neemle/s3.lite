use crate::info::sysroot::{Fixture, block_on};
use std::collections::HashMap;

pub(super) const CPUINFO: &str = "processor\t: 0\nvendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 85\nmodel name\t: Fixture CPU\nstepping\t: 7\nmicrocode\t: 0x1\ncpu MHz\t\t: 2400.5\ncache size\t: 1024 KB\nphysical id\t: 0\nflags\t\t: fpu vme\n\nprocessor\t: 1\nphysical id\t: 0\n\nprocessor\t: 2\nvendor_id\t: AuthenticAMD\nphysical id\t: 1\ncache size\t: junk\n\nbogus block\n";

pub(super) const FREQ_FILES: [(&str, &str); 12] = [
    ("cpuinfo_cur_freq", "100\n"),
    ("cpuinfo_max_freq", "300\n"),
    ("cpuinfo_min_freq", "50\n"),
    ("cpuinfo_transition_latency", "7\n"),
    ("scaling_cur_freq", "110\n"),
    ("scaling_max_freq", "290\n"),
    ("scaling_min_freq", "60\n"),
    ("scaling_available_governors", "performance powersave\n"),
    ("scaling_driver", "intel_pstate\n"),
    ("scaling_governor", "powersave\n"),
    ("related_cpus", "0\n"),
    ("scaling_setspeed", "<unsupported>\n"),
];
