import { describe, expect, it } from "vitest";

import { hostMissingCpuFeatures, missingCpuFeatures } from "./host_cpu";

// A Westmere Xeon's flags (2010; bug report #489's X5675 is one): x86-64-v2, no AVX.
const WESTMERE = `processor\t: 0
vendor_id\t: GenuineIntel
model name\t: Intel(R) Xeon(R) CPU           X5675  @ 3.07GHz
flags\t\t: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush dts acpi mmx fxsr sse sse2 ht tm pbe syscall nx pdpe1gb rdtscp lm constant_tsc arch_perfmon pebs bts rep_good nopl xtopology nonstop_tsc cpuid aperfmperf pni pclmulqdq dtes64 monitor ds_cpl vmx smx est tm2 ssse3 cx16 xtpr pdcm pcid dca sse4_1 sse4_2 popcnt aes lahf_lm epb pti ssbd ibrs ibpb stibp tpr_shadow flexpriority ept vpid dtherm ida arat vnmi flush_l1d
`;

// A Haswell (2013): the first Intel Core with all of x86-64-v3 (LZCNT is "abm" to the kernel).
const HASWELL = `processor\t: 0
flags\t\t: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 ht syscall nx pdpe1gb rdtscp lm constant_tsc pni pclmulqdq ssse3 fma cx16 pcid sse4_1 sse4_2 x2apic movbe popcnt aes xsave avx f16c rdrand lahf_lm abm cpuid_fault invpcid_single pti fsgsbase tsc_adjust bmi1 avx2 smep bmi2 erms invpcid xsaveopt
processor\t: 1
flags\t\t: fpu
`;

describe("the processor EmissaryRecomp's Linux build needs", () => {
  it("lacks x86-64-v3's features on a Westmere Xeon", () => {
    expect(missingCpuFeatures(WESTMERE)).toEqual(["FMA", "MOVBE", "AVX", "F16C", "BMI1", "AVX2", "BMI2", "LZCNT"]);
  });

  it("has them all on a Haswell (the first processor's flags)", () => {
    expect(missingCpuFeatures(HASWELL)).toEqual([]);
  });

  it("is not known without a flags line, so nothing is missing", () => {
    expect(missingCpuFeatures("processor\t: 0\nvendor_id\t: GenuineIntel\n")).toEqual([]);
  });

  it("is only checked on x64 Linux", () => {
    expect(hostMissingCpuFeatures("win32", "x64")).toEqual([]);
    expect(hostMissingCpuFeatures("darwin", "arm64")).toEqual([]);
  });
});
