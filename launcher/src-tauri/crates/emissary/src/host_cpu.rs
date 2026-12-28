//! Whether this computer's processor can run EmissaryRecomp's program (bug report #489).
//!
//! Linux releases have one build, for x86-64-v3 (AVX2, FMA, BMI2...): on an older processor it
//! writes "This build needs a processor that supports AVX2..." to its stderr, which the launcher
//! doesn't keep, and exits 1 before it opens a window or a log (the recomp's host_cpu_baseline.cpp).
//! Windows releases also have an engine for x86-64-v2 processors (engine_usa_v2.dll, missingEngine)
//! and show that message in a box of their own, so they aren't checked here. The Intel Mac release
//! needs x86-64-v3 as Linux's does, and is asked of the processor itself. Linux is checked from the kernel's
//! /proc/cpuinfo flags: the same CPUID bits as the recomp's host_isa_features.h, under the
//! kernel's names. The kernel drops "avx" when it doesn't enable AVX state, which is the recomp's
//! XCR0 check; OSXSAVE is never listed, so it isn't asked.

use regex::Regex;
use std::sync::OnceLock;

/// The recomp's feature name (host_isa_features.h) and the /proc/cpuinfo flag for it.
const V3_FEATURES: [(&str, &str); 15] = [
    // x86-64-v2
    ("SSE3", "pni"),
    ("SSSE3", "ssse3"),
    ("CMPXCHG16B", "cx16"),
    ("SSE4.1", "sse4_1"),
    ("SSE4.2", "sse4_2"),
    ("POPCNT", "popcnt"),
    ("LAHF-SAHF", "lahf_lm"),
    // x86-64-v3
    ("FMA", "fma"),
    ("MOVBE", "movbe"),
    ("AVX", "avx"),
    ("F16C", "f16c"),
    ("BMI1", "bmi1"),
    ("AVX2", "avx2"),
    ("BMI2", "bmi2"),
    ("LZCNT", "abm"),
];

/// The features the program needs that a /proc/cpuinfo lacks, by the recomp's names; empty when it
/// has them all or the text has no `flags` line (not known: the program may well run).
pub fn missing_cpu_features(cpuinfo: &str) -> Vec<String> {
    // /^flags\s*:(.*)$/m (CRLF mode: JavaScript's `.` and `$` stop at a "\r" too).
    static FLAGS: OnceLock<Regex> = OnceLock::new();
    let re = FLAGS.get_or_init(|| Regex::new(r"(?mR)^flags\s*:(.*)$").unwrap());
    let Some(line) = re.captures(cpuinfo) else {
        return Vec::new();
    };
    let flags: Vec<&str> = ppo_common::js::trim(&line[1]).split(char::is_whitespace).filter(|f| !f.is_empty()).collect();
    V3_FEATURES.iter().filter(|(_, flag)| !flags.contains(flag)).map(|(name, _)| name.to_string()).collect()
}

/// The features of [`V3_FEATURES`] this Intel Mac's processor lacks.
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
fn mac_missing_cpu_features() -> Vec<String> {
    let has = [
        ("SSE3", is_x86_feature_detected!("sse3")),
        ("SSSE3", is_x86_feature_detected!("ssse3")),
        ("CMPXCHG16B", is_x86_feature_detected!("cmpxchg16b")),
        ("SSE4.1", is_x86_feature_detected!("sse4.1")),
        ("SSE4.2", is_x86_feature_detected!("sse4.2")),
        ("POPCNT", is_x86_feature_detected!("popcnt")),
        ("FMA", is_x86_feature_detected!("fma")),
        ("MOVBE", is_x86_feature_detected!("movbe")),
        ("AVX", is_x86_feature_detected!("avx")),
        ("F16C", is_x86_feature_detected!("f16c")),
        ("BMI1", is_x86_feature_detected!("bmi1")),
        ("AVX2", is_x86_feature_detected!("avx2")),
        ("BMI2", is_x86_feature_detected!("bmi2")),
        ("LZCNT", is_x86_feature_detected!("lzcnt")),
    ];
    has.iter().filter(|(_, has)| !has).map(|(name, _)| name.to_string()).collect()
}

/// This computer's missing features (missingCpuFeatures): checked on x64 Linux and Intel Macs only, else none.
/// `platform` and `arch` are Node's names (`process.platform`, `process.arch`).
pub fn host_missing_cpu_features(platform: &str, arch: &str) -> Vec<String> {
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    if platform == "darwin" && arch == "x64" {
        return mac_missing_cpu_features();
    }
    if platform != "linux" || arch != "x64" {
        return Vec::new();
    }
    match std::fs::read("/proc/cpuinfo") {
        Ok(bytes) => missing_cpu_features(&String::from_utf8_lossy(&bytes)),
        Err(_) => Vec::new(),
    }
}

/// [`host_missing_cpu_features`] of this process (`hostMissingCpuFeatures()` with its defaults).
pub fn host_missing_cpu_features_here() -> Vec<String> {
    host_missing_cpu_features(ppo_core::Platform::current().node_name(), ppo_core::node_arch())
}

#[cfg(test)]
mod tests {
    use super::*;

    // A Westmere Xeon's flags (2010; bug report #489's X5675 is one): x86-64-v2, no AVX.
    const WESTMERE: &str = "processor\t: 0
vendor_id\t: GenuineIntel
model name\t: Intel(R) Xeon(R) CPU           X5675  @ 3.07GHz
flags\t\t: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush dts acpi mmx fxsr sse sse2 ht tm pbe syscall nx pdpe1gb rdtscp lm constant_tsc arch_perfmon pebs bts rep_good nopl xtopology nonstop_tsc cpuid aperfmperf pni pclmulqdq dtes64 monitor ds_cpl vmx smx est tm2 ssse3 cx16 xtpr pdcm pcid dca sse4_1 sse4_2 popcnt aes lahf_lm epb pti ssbd ibrs ibpb stibp tpr_shadow flexpriority ept vpid dtherm ida arat vnmi flush_l1d
";

    // A Haswell (2013): the first Intel Core with all of x86-64-v3 (LZCNT is "abm" to the kernel).
    const HASWELL: &str = "processor\t: 0
flags\t\t: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 ht syscall nx pdpe1gb rdtscp lm constant_tsc pni pclmulqdq ssse3 fma cx16 pcid sse4_1 sse4_2 x2apic movbe popcnt aes xsave avx f16c rdrand lahf_lm abm cpuid_fault invpcid_single pti fsgsbase tsc_adjust bmi1 avx2 smep bmi2 erms invpcid xsaveopt
processor\t: 1
flags\t\t: fpu
";

    #[test]
    fn lacks_x86_64_v3s_features_on_a_westmere_xeon() {
        assert_eq!(missing_cpu_features(WESTMERE), ["FMA", "MOVBE", "AVX", "F16C", "BMI1", "AVX2", "BMI2", "LZCNT"]);
    }

    #[test]
    fn has_them_all_on_a_haswell_the_first_processors_flags() {
        assert!(missing_cpu_features(HASWELL).is_empty());
    }

    #[test]
    fn is_not_known_without_a_flags_line_so_nothing_is_missing() {
        assert!(missing_cpu_features("processor\t: 0\nvendor_id\t: GenuineIntel\n").is_empty());
    }

    #[test]
    fn is_only_checked_on_x64_linux_and_intel_macs() {
        assert!(host_missing_cpu_features("win32", "x64").is_empty());
        assert!(host_missing_cpu_features("darwin", "arm64").is_empty());
    }

    /// macOS's own answer for each feature it has a name for.
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    #[test]
    fn an_intel_macs_answer_is_macoss_own() {
        let missing = host_missing_cpu_features("darwin", "x64");
        for (name, key) in [("AVX", "avx1_0"), ("AVX2", "avx2_0"), ("FMA", "fma"), ("BMI1", "bmi1"), ("BMI2", "bmi2"), ("F16C", "f16c")] {
            let out = std::process::Command::new("/usr/sbin/sysctl").args(["-n", &format!("hw.optional.{key}")]).output().unwrap();
            let has = String::from_utf8_lossy(&out.stdout).trim() == "1";
            assert_eq!(missing.iter().any(|m| m == name), !has, "{name}");
        }
    }
}
