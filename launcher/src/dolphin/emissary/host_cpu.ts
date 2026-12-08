// Whether this computer's processor can run EmissaryRecomp's program (bug report #489).
//
// Linux releases have one build, for x86-64-v3 (AVX2, FMA, BMI2...): on an older processor it
// writes "This build needs a processor that supports AVX2..." to its stderr, which the launcher
// doesn't keep, and exits 1 before it opens a window or a log (the recomp's host_cpu_baseline.cpp).
// Windows releases also have an engine for x86-64-v2 processors (engine_usa_v2.dll, missingEngine)
// and show that message in a box of their own, so only Linux is checked here, from the kernel's
// /proc/cpuinfo flags: the same CPUID bits as the recomp's host_isa_features.h, under the
// kernel's names. The kernel drops "avx" when it doesn't enable AVX state, which is the recomp's
// XCR0 check; OSXSAVE is never listed, so it isn't asked.

import fs from "fs";

/** The recomp's feature name (host_isa_features.h) and the /proc/cpuinfo flag for it. */
const V3_FEATURES: readonly (readonly [string, string])[] = [
  // x86-64-v2
  ["SSE3", "pni"],
  ["SSSE3", "ssse3"],
  ["CMPXCHG16B", "cx16"],
  ["SSE4.1", "sse4_1"],
  ["SSE4.2", "sse4_2"],
  ["POPCNT", "popcnt"],
  ["LAHF-SAHF", "lahf_lm"],
  // x86-64-v3
  ["FMA", "fma"],
  ["MOVBE", "movbe"],
  ["AVX", "avx"],
  ["F16C", "f16c"],
  ["BMI1", "bmi1"],
  ["AVX2", "avx2"],
  ["BMI2", "bmi2"],
  ["LZCNT", "abm"],
];

/**
 * The features the program needs that a /proc/cpuinfo lacks, by the recomp's names; empty when it
 * has them all or the text has no `flags` line (not known: the program may well run).
 */
export function missingCpuFeatures(cpuinfo: string): string[] {
  const line = /^flags\s*:(.*)$/m.exec(cpuinfo);
  if (!line) {
    return [];
  }
  const flags = new Set(line[1].trim().split(/\s+/));
  return V3_FEATURES.filter(([, flag]) => !flags.has(flag)).map(([name]) => name);
}

/** This computer's missing features (missingCpuFeatures): checked on x64 Linux only, else none. */
export function hostMissingCpuFeatures(platform: string = process.platform, arch: string = process.arch): string[] {
  if (platform !== "linux" || arch !== "x64") {
    return [];
  }
  try {
    return missingCpuFeatures(fs.readFileSync("/proc/cpuinfo", "utf-8"));
  } catch {
    return [];
  }
}
