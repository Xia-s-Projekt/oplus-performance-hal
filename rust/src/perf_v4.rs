// v4 appended transactions (codes 170-174) for the OPlus Performance HAL.
//
// Ground truth for these five methods comes from the OS16 donor service and
// its framework client, because the v1 AIDL in this tree stops at 169:
//   * signatures/codes: BpPerformance demangled symbols in V4-ndk.so and the
//     IPerformance$Stub$Proxy transaction codes (0xaa/0xab/0xac) in the
//     framework smali;
//   * parcelable field order: vendor.oplus.hardware.performance.TaskWakeInfo
//     and ThreadInfo writeToParcel in the same framework;
//   * node paths and side effects: llvm-objdump xrefs in the donor
//     `vendor-oplus-hardware-performance-V1-service` (see
//     port_audit/findings/perf_aidl_re.md and perf_implementation.md).
//
// The code here is std-only and host-testable: no binder and no file I/O in
// the pure helpers. The HAL calls the node-writing functions and serialises
// the returned structs through the existing AParcel helpers in wire.rs.

use std::fs;

pub const NODE_RT_INFO: &str = "/proc/waker_identify/rt_info";
pub const NODE_WAKER_INFO: &str = "/proc/waker_identify/waker_info";
pub const NODE_SCHED_PROP: &str = "/proc/oplus_scheduler/sched_assist/sched_prop";
pub const NODE_WATERMARK: &str = "/proc/sys/vm/watermark_scale_factor";
pub const NODE_HIGH_WATER: &str = "/high_watermark_ratio";

/// TaskWakeInfo.ret: 1 on a successful query, -1 when the node has no data.
pub const WAKE_RET_OK: i32 = 1;
pub const WAKE_RET_ERR: i32 = -1;

/// -EINVAL, the donor's answer for an unsupported MmWatermarkScale / value.
pub const MM_EINVAL: i32 = -22;

/// One ThreadInfo record. Field order is the framework's writeToParcel order:
/// pid, tid, SourcePid, utils, nice, WakeCnt, totalWakeCnt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadInfo {
    pub pid: i32,
    pub tid: i32,
    pub source_pid: i32,
    pub utils: i32,
    pub nice: i32,
    pub wake_cnt: i32,
    pub total_wake_cnt: i32,
}

/// The reply of getWakeThreadsAffinityOrdered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskWakeInfo {
    pub ret: i32,
    pub list: Vec<ThreadInfo>,
}

/// C `atoi` for a single field: optional sign, leading decimal digits, no
/// digits => 0. The donor parses every node field with atoi.
pub fn atoi(field: &str) -> i32 {
    let s = field.trim_start();
    let (sign, digits) = match s.as_bytes().first() {
        Some(b'-') => (-1i32, &s[1..]),
        Some(b'+') => (1i32, &s[1..]),
        _ => (1i32, s),
    };
    let n: i64 = digits
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .fold(0i64, |acc, b| acc.saturating_mul(10) + i64::from(b - b'0'));
    (n.min(i32::MAX as i64) as i32).wrapping_mul(sign)
}

/// setWakeSeedThread builds `handle;arg2;arg1` (the two booleans are written
/// in that order by the donor: the second parameter selects the first ";0"/";1"
/// suffix, the first parameter the second one).
pub fn wake_seed_message(handle: &str, arg1: bool, arg2: bool) -> String {
    format!(
        "{};{};{}",
        handle,
        if arg2 { '1' } else { '0' },
        if arg1 { '1' } else { '0' }
    )
}

/// setExtSchedProp writes the two string parameters separated by a space.
pub fn sched_prop_message(first: &str, second: &str) -> String {
    format!("{} {}", first, second)
}

/// Parse the lines of /proc/waker_identify/waker_info into a TaskWakeInfo.
/// Each line is seven ';'-separated ints; `limit` caps the record count.
/// The donor initialises ret to -1, sets it to 1 on a non-NULL node, and caps
/// the vector at the caller's `size` argument.
pub fn parse_wake_threads(text: &str, limit: i32) -> TaskWakeInfo {
    let err = TaskWakeInfo { ret: WAKE_RET_ERR, list: Vec::new() };
    if limit < 0 {
        return err;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed == "NULL" {
        return err;
    }
    if limit == 0 {
        return TaskWakeInfo { ret: WAKE_RET_OK, list: Vec::new() };
    }
    let mut list = Vec::new();
    for line in trimmed.lines() {
        let f: Vec<&str> = line.split(';').collect();
        if f.len() < 7 {
            continue;
        }
        list.push(ThreadInfo {
            pid: atoi(f[0]),
            tid: atoi(f[1]),
            // Donor struct offsets: +8 SourcePid, +12 utils, +16 nice,
            // +20 totalWakeCnt, +24 WakeCnt; the framework writes them in
            // the declaration order used here.
            source_pid: atoi(f[4]),
            utils: atoi(f[3]),
            nice: atoi(f[5]),
            wake_cnt: atoi(f[6]),
            total_wake_cnt: atoi(f[2]),
        });
        if list.len() as i32 >= limit {
            break;
        }
    }
    TaskWakeInfo { ret: WAKE_RET_OK, list }
}

/// Argument validation for writeMMParameters. Only scale 0 (watermark) with a
/// positive integer value is accepted; everything else is -EINVAL.
pub fn mm_value_valid(scale: i32, value: &str) -> bool {
    scale == 0 && atoi(value.trim()) > 0
}

fn write_node(path: &str, value: &str) -> Result<(), i32> {
    fs::write(path, value.as_bytes()).map_err(|e| -e.raw_os_error().unwrap_or(1))
}

fn read_node(path: &str) -> Result<String, i32> {
    fs::read_to_string(path).map_err(|e| -e.raw_os_error().unwrap_or(1))
}

/// 170: write the composed seed message to rt_info, then read back the
/// integer the kernel reports there. Errors from open/write are returned as
/// negative errno, matching the donor.
pub fn set_wake_seed_thread(handle: &str, arg1: bool, arg2: bool) -> i32 {
    let message = wake_seed_message(handle, arg1, arg2);
    if let Err(rc) = write_node(NODE_RT_INFO, &message) {
        return rc;
    }
    match read_node(NODE_RT_INFO) {
        Ok(text) => atoi(text.trim()),
        Err(rc) => rc,
    }
}

/// 171: post the handle to waker_info, then parse the kernel's reply.
pub fn get_wake_threads_affinity_ordered(handle: &str, size: i32) -> TaskWakeInfo {
    if write_node(NODE_WAKER_INFO, handle).is_err() {
        return TaskWakeInfo { ret: WAKE_RET_ERR, list: Vec::new() };
    }
    match read_node(NODE_WAKER_INFO) {
        Ok(text) => parse_wake_threads(&text, size),
        Err(_) => TaskWakeInfo { ret: WAKE_RET_ERR, list: Vec::new() },
    }
}

/// 172: void method; the error, if any, is the binder status.
pub fn set_ext_sched_prop(first: &str, second: &str) -> Result<(), i32> {
    write_node(NODE_SCHED_PROP, &sched_prop_message(first, second))
}

/// 173: diagnostic read of the high watermark ratio. The donor reads
/// /high_watermark_ratio (falling back to the vm sysctl on kernels without it)
/// and returns its text verbatim.
pub fn read_mm_parameters(_scale: i32) -> String {
    for path in [NODE_HIGH_WATER, NODE_WATERMARK] {
        if let Ok(text) = read_node(path) {
            return text.trim_end_matches('\n').to_owned();
        }
    }
    String::new()
}

/// 174: write the value to the vm watermark sysctl. 0 on success, -EINVAL for
/// an unsupported scale/value, -errno when the node cannot be written.
pub fn write_mm_parameters(scale: i32, value: &str) -> i32 {
    if !mm_value_valid(scale, value) {
        return MM_EINVAL;
    }
    match write_node(NODE_WATERMARK, value) {
        Ok(()) => 0,
        Err(rc) => rc,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_seed_message_follows_donor_suffix_order() {
        assert_eq!(wake_seed_message("pkg", false, false), "pkg;0;0");
        assert_eq!(wake_seed_message("pkg", false, true), "pkg;1;0");
        assert_eq!(wake_seed_message("pkg", true, false), "pkg;0;1");
        assert_eq!(wake_seed_message("pkg", true, true), "pkg;1;1");
    }

    #[test]
    fn sched_prop_uses_a_space_separator() {
        assert_eq!(sched_prop_message("top", "0"), "top 0");
    }

    #[test]
    fn wake_lines_map_to_the_framework_field_order() {
        let text = "100;200;30;4;5;6;7\n101;201;31;41;51;61;71\n";
        let info = parse_wake_threads(text, 10);
        assert_eq!(info.ret, WAKE_RET_OK);
        assert_eq!(info.list.len(), 2);
        assert_eq!(
            info.list[0],
            ThreadInfo {
                pid: 100,
                tid: 200,
                source_pid: 5,
                utils: 4,
                nice: 6,
                wake_cnt: 7,
                total_wake_cnt: 30,
            }
        );
        assert_eq!(info.list[1].pid, 101);
    }

    #[test]
    fn wake_limit_null_and_negative_inputs() {
        let text = "1;2;3;4;5;6;7\n8;9;10;11;12;13;14\n";
        assert_eq!(parse_wake_threads(text, 1).list.len(), 1);
        assert_eq!(parse_wake_threads(text, 0), TaskWakeInfo { ret: WAKE_RET_OK, list: vec![] });
        assert_eq!(parse_wake_threads("NULL", 8).ret, WAKE_RET_ERR);
        assert_eq!(parse_wake_threads(text, -1).ret, WAKE_RET_ERR);
    }

    #[test]
    fn atoi_matches_c_conversion() {
        assert_eq!(atoi("  42rest"), 42);
        assert_eq!(atoi("-7"), -7);
        assert_eq!(atoi("+9"), 9);
        assert_eq!(atoi("abc"), 0);
    }

    #[test]
    fn mm_validation_rejects_unknown_scales_and_values() {
        assert!(mm_value_valid(0, "150"));
        assert!(!mm_value_valid(1, "150"));
        assert!(!mm_value_valid(0, "0"));
        assert!(!mm_value_valid(0, "-5"));
        assert!(!mm_value_valid(0, "junk"));
    }
}
