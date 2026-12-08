// Copyright 2026 Brawl Online
// SPDX-License-Identifier: GPL-2.0-or-later

// Sonic Riders Tournament Edition's CPU skinning loop in C++.
//
// The game skins its characters' meshes on the CPU: main.dol 0x80022444 blends two of a mesh's
// bone matrices per vertex by a 16-bit weight, then transforms the vertex's position (floats) and
// normal (signed bytes) into buffers the GPU draws from. In a 4-player race it is the costliest
// guest function, about a tenth of the CPU thread. SkinLoopHook runs the function's vertex loop
// (0x80022558-0x80022734) and leaves memory, the registers, CR0, FPSCR and CTR as the loop's own
// code leaves them:
//
// - fmuls/fadds/fsubs of singles: the single-precision operation (Dolphin computes them in double
//   and rounds; for single inputs that is the same: a product of two singles is exact in double,
//   and a sum rounded twice from 53 bits to 24 is rounded right).
// - fmadds: a * c + b rounded once to single, as Jit64 computes it in sessions (Core.AccurateFmadds
//   on: a host FMA in single precision, or the tie fix-up of Interpreter_FPUtils.h's
//   NI_madd_msub). a and c are singles, so a * c is exact in double and the double sum is the
//   double FMA; rounding that to single is right except at a tie, which Madd breaks with the
//   sum's error as NI_madd_msub does, before the host rounds (and with FPSCR[NI] flushes).
// - psq_l/psq_st with the function's GQRs: u16 / 2^14 weights, s8 / 2^6 normals, stores clamped
//   and truncated as Jit64's quantizer does.
//
// The host computes each operation as the JIT's code does, in the same MXCSR: with FPSCR[NI] (the
// game sets it) tiny results flush to zero in both. It runs only what it computes exactly without
// NaN, infinity or FPSCR exception bookkeeping: every float it reads below 2^57 (no result
// reaches infinity), and without FPSCR[NI] also zero or a multiple of 2^-56 (every result then
// zero or a multiple of 2^-126: never denormal, where a single rounds at another bit),
// round-to-nearest, the function's GQRs and f8 = 1.0, all its memory in MEM1/MEM2 with the
// outputs overlapping nothing the loop reads, and the loop's code the one it reproduces. A vertex
// outside that runs the guest's code (the hook runs the instruction it replaced and the guest goes
// on). Which vertices run here depends only on guest state, the same on every machine.
//
// RunFma, on hosts with FMA instructions (with FPSCR[NI]), does the three rows of each step in one
// vector: a single-precision FMA is fmadds itself, as Jit64 emits it on such a host. Run, the
// scalar version, gives the same bits.
//
// Emulated time: each vertex charges the cycles of the guest instructions it stands for, and the
// hook gives the CPU back at the loop top once the slice's cycles are spent, where the guest's own
// block ends too, so CoreTiming's events come at about the same vertex as with the guest code
// rather than after the whole mesh.
//
// The hook is a guest-visible change (the JIT ends a block at a hook, and the time charged is not
// the JIT's to the cycle), so every machine of a whole-machine session must run it
// (MachineSession's PROTOCOL_VERSION 8).
//
// PPR_RIDERS_SKIN: unset/1 this, 0 the guest code, check: the guest code, with this run beside it
// into copies and compared at the loop's end (WARN log lines for differences, a summary every
// 2,000 compared calls).

#include "Core/HLE/HLE_RidersSkin.h"

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <vector>

#include "Common/CommonTypes.h"
#include "Common/Config/Config.h"
#include "Common/CPUDetect.h"
#include "Common/FloatUtils.h"
#include "Common/Intrinsics.h"
#include "Common/Logging/Log.h"
#include "Common/Swap.h"
#include "Core/Config/MainSettings.h"
#include "Core/Core.h"
#include "Core/CoreTiming.h"
#include "Core/HW/Memmap.h"
#include "Core/PowerPC/Gekko.h"
#include "Core/PowerPC/Interpreter/Interpreter.h"
#include "Core/PowerPC/MMU.h"
#include "Core/PowerPC/PPCTables.h"
#include "Core/PowerPC/PowerPC.h"
#include "Core/Rollback/MachineSession.h"
#include "Core/System.h"

namespace HLE_RidersSkin
{
namespace
{
constexpr u32 LOOP = 0x80022558;      // lbz r3, 0(r8): the loop top, bdnz's target
constexpr u32 LOOP_END = 0x80022738;  // after the bdnz
constexpr u32 LOOP_WORDS = (LOOP_END - LOOP) / 4;
constexpr u32 LBZ_R3_0_R8 = 0x88680000;
constexpr u32 CONST_OFFSET = 0x96C;  // lfs f0, 0x96c(r2): the weight a blend needs
constexpr u32 GQR6 = 0x06060606;     // s8, scale 6, loads and stores (the normals)
constexpr u32 GQR7 = 0x0E050E05;     // u16, scale 14 (the weights)

// The loop's instructions (main.dol of GXSRTE), read before every call.
constexpr std::array<u32, LOOP_WORDS> CODE = {
    0x88680000, 0x88080001, 0x1C630030, 0x1C000030, 0x7C7F1A14, 0x7CBF0214,
    0xE128F002, 0x7C033040, 0xED484828, 0x40820014, 0x7C053840, 0x4082000C,
    0xFC098000, 0x41820110, 0xC002096C, 0xFC0A0040, 0x40800038, 0xC3830000,
    0xC3630004, 0xC3430008, 0xC323000C, 0xC3030010, 0xC2E30014, 0xC2C30018,
    0xC2A3001C, 0xC2830020, 0xC2630024, 0xC2430028, 0xC223002C, 0x480000C4,
    0xC0050000, 0xC0450004, 0xC0250008, 0xECE002B2, 0xC005000C, 0xECC202B2,
    0xC0650010, 0xECA102B2, 0xC0450014, 0xC0250018, 0xEC8002B2, 0xC005001C,
    0xEC6302B2, 0xC2050020, 0xEC4202B2, 0xC1A50024, 0xC1850028, 0xEC2102B2,
    0xC165002C, 0xEC0002B2, 0xC2E30000, 0xEE1002B2, 0xC2C30004, 0xC2A30008,
    0xEDAD02B2, 0xC283000C, 0xED8C02B2, 0xC2630010, 0xED4B02B2, 0xC2430014,
    0xC2230018, 0xEF973A7A, 0xC163001C, 0xEF76327A, 0xC0E30020, 0xEF552A7A,
    0xC0C30024, 0xC0A30028, 0xEF34227A, 0xC083002C, 0xEF131A7A, 0xEEF2127A,
    0xEED10A7A, 0xEEAB027A, 0xEE87827A, 0xEE666A7A, 0xEE45627A, 0xEE24527A,
    0xFE004890, 0x7C661B78, 0x7CA72B78, 0xC01B0004, 0xC07B0000, 0xEC5B0032,
    0xC09B0008, 0xEC370032, 0xEC130032, 0xEC5C10FA, 0xEC3808FA, 0xEC1400FA,
    0xEC5A113A, 0xEC36093A, 0xEC12013A, 0xEC59102A, 0xEC35082A, 0xEC11002A,
    0xD05A0000, 0xD03A0004, 0xD01A0008, 0xE069E000, 0xE009E001, 0xE089E002,
    0xEC5B0032, 0xEC370032, 0xEC130032, 0xEC5C10FA, 0xEC3808FA, 0xEC1400FA,
    0xEFFA113A, 0xEFD6093A, 0xEFB2013A, 0xF3EAE000, 0xF3CAE001, 0xF3AAE002,
    0x39080004, 0x3B7B000C, 0x3B5A000C, 0x39290003, 0x394A0003, 0x4200FE24,
};

// The loop's paths, as instruction indexes [first, last] from LOOP.
struct Span
{
  u32 first, last;
};
constexpr Span COMMON{0, 9};    // two lbz, two mulli, two add, psq_l, cmplw r3,r6, fsubs, bne
constexpr Span SAME_A{10, 11};  // cmplw r5,r7, bne
constexpr Span SAME_B{12, 13};  // fcmpu f9,f16, beq: the last vertex's matrix again
constexpr Span CHECK{14, 16};   // lfs f0, fcmpo f10,f0, bge
constexpr Span COPY{17, 29};    // weight ~1: the first matrix as it is
constexpr Span BLEND{30, 77};   // the two matrices mixed
constexpr Span KEEP{78, 80};    // fmr f16,f9, mr r6,r3, mr r7,r5
constexpr Span XFORM{81, 119};  // position and normal, the pointers, bdnz

// Cycles of each path, as Dolphin charges its instructions.
struct Cycles
{
  u32 common, same_a, same_b, check, copy, blend, keep, xform;
};

const Cycles& PathCycles()
{
  static const Cycles cycles = [] {
    const auto sum = [](Span s) {
      u32 n = 0;
      for (u32 i = s.first; i <= s.last; ++i)
        n += PPCTables::GetOpInfo(UGeckoInstruction{CODE[i]}, LOOP + 4 * i)->num_cycles;
      return n;
    };
    return Cycles{sum(COMMON), sum(SAME_A), sum(SAME_B), sum(CHECK),
                  sum(COPY),   sum(BLEND),  sum(KEEP),   sum(XFORM)};
  }();
  return cycles;
}

enum class Mode
{
  Native,
  Guest,
  Check,
};

Mode GetMode()
{
  static const Mode mode = [] {
    const char* v = std::getenv("PPR_RIDERS_SKIN");
    if (!v)
      return Mode::Native;
    if (std::strcmp(v, "check") == 0)
      return Mode::Check;
    return std::atoi(v) != 0 ? Mode::Native : Mode::Guest;
  }();
  return mode;
}

// `bytes` bytes at `addr` in host memory, or nullptr if they are not all in MEM1 or MEM2.
u8* HostRange(Memory::MemoryManager& memory, u32 addr, u64 bytes)
{
  const u32 seg = addr >> 28;
  const u64 off = addr & 0x0FFFFFFF;
  if ((seg == 0x8 || seg == 0xC) && off + bytes <= memory.GetRamSizeReal())
    return memory.GetRAM() + off;
  if ((seg == 0x9 || seg == 0xD) && memory.GetEXRAM() && off + bytes <= memory.GetExRamSizeReal())
    return memory.GetEXRAM() + off;
  return nullptr;
}

bool Overlap(const u8* a, u64 a_len, const u8* b, u64 b_len)
{
  return a < b + b_len && b < a + a_len;
}

inline u32 Load32(const u8* p)
{
  u32 v;
  std::memcpy(&v, p, 4);
  return Common::swap32(v);
}

inline float LoadF(const u8* p)
{
  return std::bit_cast<float>(Load32(p));
}

inline void StoreF(u8* p, float f)
{
  const u32 v = Common::swap32(std::bit_cast<u32>(f));
  std::memcpy(p, &v, 4);
}

// The floats the loop may read: below 2^57 (blends stay below 2^61, transforms below 2^121), and
// without FPSCR[NI] zero or normal with their lowest set bit at 2^-56 or above (weights are
// multiples of 2^-14, so blended matrices are multiples of 2^-70 and transformed positions of
// 2^-126).
constexpr u32 MAX_EXP_READ = 127 + 56;
constexpr int MIN_BIT_READ = -56;
// A matrix entry left in a register by an earlier vertex: below 2^61, a multiple of 2^-70.
constexpr u32 MAX_EXP_CARRIED = 127 + 60;
constexpr int MIN_BIT_CARRIED = -70;
// No lowest bit (FPSCR[NI]: denormals too).
constexpr int ANY_BIT = std::numeric_limits<int>::min();

inline bool SafeBits(u32 bits, int min_bit, u32 max_exp)
{
  if ((bits & 0x7FFFFFFF) == 0)
    return true;
  const u32 exp = (bits >> 23) & 0xFF;
  if (exp > max_exp)
    return false;
  if (min_bit == ANY_BIT)
    return true;
  if (exp == 0)
    return false;
  const u32 mantissa = (bits & 0x7FFFFF) | 0x800000;
  return static_cast<int>(exp) - 150 + std::countr_zero(mantissa) >= min_bit;
}

// A register value the loop may carry in as a matrix entry.
bool SafeCarried(double d, bool ftz)
{
  const float f = static_cast<float>(d);
  return static_cast<double>(f) == d &&
         SafeBits(std::bit_cast<u32>(f), ftz ? ANY_BIT : MIN_BIT_CARRIED, MAX_EXP_CARRIED);
}

#if defined(_MSC_VER) && !defined(__clang__)
#define RIDERS_SKIN_NOINLINE __declspec(noinline)
#else
#define RIDERS_SKIN_NOINLINE [[gnu::noinline]]
#endif

// s, the double sum p + b (p exact in double), when it is halfway between two singles: moved one
// double ulp toward the exact sum (s plus the error 2Sum gives), so that the host's rounding to
// single goes the exact sum's way (Interpreter_FPUtils.h's NI_madd_msub does the same).
RIDERS_SKIN_NOINLINE double BreakTie(double p, double b, double s)
{
  const double bb = s - p;
  const double e = (p - (s - bb)) + (b - bb);
  if (e == 0.0)
    return s;
  const u64 bits = std::bit_cast<u64>(s);
  return std::bit_cast<double>((e > 0.0) == (s > 0.0) ? bits + 1 : bits - 1);
}

// fmadds: a * c + b rounded once to single.
inline float Madd(float a, float c, float b)
{
  const double p = static_cast<double>(a) * static_cast<double>(c);
  const double s = p + static_cast<double>(b);
  const u64 bits = std::bit_cast<u64>(s);
  if ((bits & 0x1FFFFFFF) == 0x10000000) [[unlikely]]
    return static_cast<float>(BreakTie(p, static_cast<double>(b), s));
  return static_cast<float>(s);
}

// psq_st with GQR6 (s8, scale 6), one value: Jit64's quantizer (scale, clamp, truncate).
inline u8 QuantizeS8(float v)
{
  float x = v * 64.0f;
  x = x > -128.0f ? x : -128.0f;
  x = x < 127.0f ? x : 127.0f;
  return static_cast<u8>(static_cast<s8>(static_cast<s32>(x)));
}

// The registers the loop reads and writes.
struct RegFile
{
  std::array<u32, 32> gpr;
  std::array<PowerPC::PairedSingle, 32> ps;
  u32 ctr;
  u32 cr0;
  u32 fpscr;
  u32 gqr6, gqr7;
};

RegFile LoadRegs(const PowerPC::PowerPCState& ppc)
{
  RegFile r;
  std::copy(std::begin(ppc.gpr), std::end(ppc.gpr), r.gpr.begin());
  std::copy(std::begin(ppc.ps), std::end(ppc.ps), r.ps.begin());
  r.ctr = CTR(ppc);
  r.cr0 = ppc.cr.GetField(0);
  r.fpscr = ppc.CurrentFPSCR();
  r.gqr6 = GQR(ppc, 6);
  r.gqr7 = GQR(ppc, 7);
  return r;
}

void StoreRegs(PowerPC::PowerPCState& ppc, const RegFile& r)
{
  std::copy(r.gpr.begin(), r.gpr.end(), std::begin(ppc.gpr));
  std::copy(r.ps.begin(), r.ps.end(), std::begin(ppc.ps));
  CTR(ppc) = r.ctr;
  ppc.cr.SetField(0, r.cr0);
  // RN and NI are unchanged (only FPRF is written), so the host rounding mode stays.
  ppc.fpscr.Hex = r.fpscr;
  ppc.fprf_lazy = 0;
}

// What a call may run natively, from the loop top's registers.
struct Plan
{
  const u8* table = nullptr;  // r8: per vertex the two matrix indexes and the u16 weight
  const u8* pos = nullptr;    // r27: positions, 3 floats
  const u8* nrm = nullptr;    // r9: normals, 3 s8
  const u8* pal = nullptr;    // r31: the matrices, 12 floats each
  u8* pos_out = nullptr;      // r26
  u8* nrm_out = nullptr;      // r10
  float one = 0;              // f8 (1.0)
  float k = 0;                // the weight a blend needs (0x96c(r2))
  bool ftz = false;           // FPSCR[NI]
  int min_bit = 0;            // SafeBits's lowest bit for what the loop reads
  u32 n = 0;                  // vertices from here it may look at
};


// The vertices from the loop top that may run natively (at most `window`; Run checks each one's
// floats as it reads them); false if none may.
bool MakePlan(Memory::MemoryManager& memory, const RegFile& r, u32 window, Plan& p)
{
  window = std::min(window, r.ctr);
  if (window == 0)
      return false;
  // The loop's code.
  static const std::array<u8, 4 * LOOP_WORDS> code_bytes = [] {
    std::array<u8, 4 * LOOP_WORDS> b{};
    for (u32 i = 0; i < LOOP_WORDS; ++i)
    {
      const u32 v = Common::swap32(CODE[i]);
      std::memcpy(&b[4 * i], &v, 4);
    }
    return b;
  }();
  const u8* const code = HostRange(memory, LOOP, code_bytes.size());
  if (!code || std::memcmp(code, code_bytes.data(), code_bytes.size()) != 0)
      return false;

  // The state the function set up: its GQRs, round-to-nearest, f8 = 1.0.
  if (r.gqr6 != GQR6 || r.gqr7 != GQR7 || (r.fpscr & 0x3) != 0)
      return false;
  if (r.ps[8].PS0AsDouble() != 1.0)
      return false;
  p.one = 1.0f;
  p.ftz = (r.fpscr & 0x4) != 0;
  p.min_bit = p.ftz ? ANY_BIT : MIN_BIT_READ;

  const u32 r8 = r.gpr[8], r9 = r.gpr[9], r10 = r.gpr[10], r26 = r.gpr[26], r27 = r.gpr[27],
            r31 = r.gpr[31];
  p.table = HostRange(memory, r8, 4ull * window);
  if (!p.table)
      return false;
  u32 max_index = 0;
  for (u32 i = 0; i < window; ++i)
    max_index = std::max({max_index, u32{p.table[4 * i]}, u32{p.table[4 * i + 1]}});
  const u64 pal_bytes = 48ull * (max_index + 1);
  p.pal = HostRange(memory, r31, pal_bytes);
  p.pos = HostRange(memory, r27, 12ull * window);
  p.nrm = HostRange(memory, r9, 3ull * window);
  p.pos_out = HostRange(memory, r26, 12ull * window);
  p.nrm_out = HostRange(memory, r10, 3ull * window);
  const u8* const kp = HostRange(memory, r.gpr[2] + CONST_OFFSET, 4);
  if (!p.pal || !p.pos || !p.nrm || !p.pos_out || !p.nrm_out || !kp)
      return false;
  // The outputs must not change anything the loop reads later (nor each other).
  const u64 out_pos_len = 12ull * window, out_nrm_len = 3ull * window;
  for (const auto& [o, olen] :
       {std::pair{p.pos_out, out_pos_len}, std::pair{p.nrm_out, out_nrm_len}})
  {
    if (Overlap(o, olen, p.table, 4ull * window) || Overlap(o, olen, p.pos, 12ull * window) ||
        Overlap(o, olen, p.nrm, 3ull * window) || Overlap(o, olen, p.pal, pal_bytes) ||
        Overlap(o, olen, kp, 4) || Overlap(o, olen, code, code_bytes.size()))
    {
      return false;
    }
  }
  if (Overlap(p.pos_out, out_pos_len, p.nrm_out, out_nrm_len))
      return false;
  p.k = LoadF(kp);
  if (std::isnan(p.k))
      return false;

  p.n = window;
  return true;
}

// A float compare's CR field and FPSCR[FPCC].
constexpr u32 FPCC_LT = 8, FPCC_GT = 4, FPCC_EQ = 2;

// What a run leaves in the registers.
struct Result
{
  u32 done = 0;     // vertices run
  u32 cycles = 0;   // their guest instructions' cycles
  bool ended = false;  // stopped for the budget (else for a vertex it can't run, or the window)
  u32 r0 = 0, r3 = 0, r5 = 0, r6 = 0, r7 = 0;
  bool matrix_set = false;  // f17-f28 written (a vertex that did not reuse the last matrix)
  bool blended = false;     // a vertex of the run blended (f5-f7, f11-f13, f16's ps1)
  bool last_blended = false;
  float m[12]{};  // f28, f27, ..., f17
  float f16 = 0;  // ps0: the weight of the last vertex that set the matrix
  float a7 = 0, a8 = 0, a9 = 0, a10 = 0, b8 = 0, b9 = 0, b10 = 0, b11 = 0;  // the last blend's
  float one_minus_w = 0, w = 0;
  float f0 = 0, f1 = 0, f2 = 0, nx = 0, nz = 0, f29 = 0, f30 = 0, f31 = 0;
  u32 cr0 = 0;  // the last compare's FPCC
};

// Runs vertices of the plan from the loop top's registers until `budget` cycles are spent (one
// at least), the plan's vertices are done, or a vertex reads a float it can't run (or would reuse
// a matrix it can't trust).
void Run(const RegFile& r, const Plan& p, s64 budget, u8* pos_out, u8* nrm_out, Result& x)
{
  const Cycles& cy = PathCycles();
  const u32 r31 = r.gpr[31];
  u32 r6 = r.gpr[6], r7 = r.gpr[7];
  float m[12]{};
  // The matrix and weight the loop came in with (the guest's last vertex, if it ran one).
  const double f16_in = r.ps[16].PS0AsDouble();
  bool carried_ok = !std::isnan(f16_in);
  for (u32 j = 0; j < 12 && carried_ok; ++j)
    carried_ok = SafeCarried(r.ps[28 - j].PS0AsDouble(), p.ftz);
  if (carried_ok)
  {
    for (u32 j = 0; j < 12; ++j)
      m[j] = static_cast<float>(r.ps[28 - j].PS0AsDouble());
  }
  bool set = false;  // m and last_w are this run's
  float last_w = 0;
  const float one = p.one, k = p.k;
  const auto safe = [&p](const u8* q, u32 floats) {
    for (u32 j = 0; j < floats; ++j)
    {
      if (!SafeBits(Load32(q + 4 * j), p.min_bit, MAX_EXP_READ))
        return false;
    }
    return true;
  };
  s64 cycles = 0;
  u32 i = 0;
  for (; i < p.n; ++i)
  {
    const u8* const t = p.table + 4 * i;
    const u32 i0 = t[0], i1 = t[1];
    const u32 a_addr = r31 + i0 * 48, b_addr = r31 + i1 * 48;
    const float w =
        static_cast<float>(static_cast<u16>((t[2] << 8) | t[3])) * (1.0f / 16384.0f);
    const float omw = one - w;
    const u8* const v = p.pos + 12 * i;
    if (!safe(v, 3))
      break;
    u32 c = cy.common;
    bool reuse = false;
    if (a_addr == r6)
    {
      c += cy.same_a;
      if (b_addr == r7)
      {
        c += cy.same_b;
        if (!set && !carried_ok)
          break;
        reuse = static_cast<double>(w) == (set ? static_cast<double>(last_w) : f16_in);
      }
    }
    u32 cr0;
    bool blended = false;
    if (!reuse)
    {
      c += cy.check + cy.keep;
      const u8* const a = p.pal + 48 * i0;
      const u8* const b = p.pal + 48 * i1;
      if (!safe(a, 12) || (omw >= k && !safe(b, 12)))
        break;
      if (omw >= k)
      {
        c += cy.blend;
        float bs[12];
        for (u32 j = 0; j < 12; ++j)
          bs[j] = LoadF(b + 4 * j) * omw;
        for (u32 j = 0; j < 12; ++j)
          m[j] = Madd(LoadF(a + 4 * j), w, bs[j]);
        x.a7 = LoadF(a + 28);
        x.a8 = LoadF(a + 32);
        x.a9 = LoadF(a + 36);
        x.a10 = LoadF(a + 40);
        x.b8 = bs[8];
        x.b9 = bs[9];
        x.b10 = bs[10];
        x.b11 = bs[11];
        blended = true;
        cr0 = omw > k ? FPCC_GT : FPCC_EQ;
      }
      else
      {
        c += cy.copy;
        for (u32 j = 0; j < 12; ++j)
          m[j] = LoadF(a + 4 * j);
        cr0 = FPCC_LT;
      }
      set = true;
      last_w = w;
      r6 = a_addr;
      r7 = b_addr;
    }
    else
    {
      cr0 = FPCC_EQ;
    }
    c += cy.xform;

    const float px = LoadF(v), py = LoadF(v + 4), pz = LoadF(v + 8);
    float tx = m[1] * py, ty = m[5] * py, tz = m[9] * py;
    tx = Madd(m[0], px, tx);
    ty = Madd(m[4], px, ty);
    tz = Madd(m[8], px, tz);
    tx = Madd(m[2], pz, tx);
    ty = Madd(m[6], pz, ty);
    tz = Madd(m[10], pz, tz);
    u8* const po = pos_out + 12 * i;
    StoreF(po, m[3] + tx);
    StoreF(po + 4, m[7] + ty);
    StoreF(po + 8, m[11] + tz);

    const u8* const nv = p.nrm + 3 * i;
    const float nx = static_cast<float>(static_cast<s8>(nv[0])) * (1.0f / 64.0f);
    const float ny = static_cast<float>(static_cast<s8>(nv[1])) * (1.0f / 64.0f);
    const float nz = static_cast<float>(static_cast<s8>(nv[2])) * (1.0f / 64.0f);
    float ux = m[1] * ny, uy = m[5] * ny, uz = m[9] * ny;
    ux = Madd(m[0], nx, ux);
    uy = Madd(m[4], nx, uy);
    uz = Madd(m[8], nx, uz);
    const float f31 = Madd(m[2], nz, ux);
    const float f30 = Madd(m[6], nz, uy);
    const float f29 = Madd(m[10], nz, uz);
    u8* const no = nrm_out + 3 * i;
    no[0] = QuantizeS8(f31);
    no[1] = QuantizeS8(f30);
    no[2] = QuantizeS8(f29);

    cycles += c;
    x.r0 = i1 * 48;
    x.r3 = a_addr;
    x.r5 = b_addr;
    x.cr0 = cr0;
    x.w = w;
    x.one_minus_w = omw;
    x.last_blended = blended;
    x.blended |= blended;
    x.f0 = uz;
    x.f1 = uy;
    x.f2 = ux;
    x.nx = nx;
    x.nz = nz;
    x.f29 = f29;
    x.f30 = f30;
    x.f31 = f31;
    if (cycles >= budget)
    {
      ++i;
      x.ended = true;
      break;
    }
  }
  x.done = i;
  x.cycles = static_cast<u32>(cycles);
  x.r6 = r6;
  x.r7 = r7;
  x.matrix_set = set;
  if (set)
  {
    std::copy(std::begin(m), std::end(m), x.m);
    x.f16 = last_w;
  }
}

#if defined(_M_X86_64)
#if defined(__GNUC__) || defined(__clang__)
#define RIDERS_SKIN_FMA [[gnu::target("fma,sse4.1,ssse3")]]
#else
#define RIDERS_SKIN_FMA
#endif

// Four big-endian floats (16 bytes at q) in a vector.
RIDERS_SKIN_FMA inline __m128 LoadRow(const u8* q, __m128i bswap)
{
  return _mm_castsi128_ps(
      _mm_shuffle_epi8(_mm_loadu_si128(reinterpret_cast<const __m128i*>(q)), bswap));
}

// A matrix's rows as its columns (m0 m4 m8 0, m1 m5 m9 0, m2 m6 m10 0, m3 m7 m11 0).
// Whether any of the four floats reaches 2^57 (or is infinite or NaN).
RIDERS_SKIN_FMA inline bool Unsafe(__m128 v)
{
  const __m128i e = _mm_and_si128(_mm_castps_si128(v), _mm_set1_epi32(0x7F800000));
  return _mm_movemask_epi8(_mm_cmpgt_epi32(e, _mm_set1_epi32(MAX_EXP_READ << 23))) != 0;
}

RIDERS_SKIN_FMA inline void Columns(__m128 a, __m128 b, __m128 c, __m128 (&col)[4])
{
  const __m128 z = _mm_setzero_ps();
  const __m128 t0 = _mm_unpacklo_ps(a, b), t1 = _mm_unpacklo_ps(c, z);
  const __m128 t2 = _mm_unpackhi_ps(a, b), t3 = _mm_unpackhi_ps(c, z);
  col[0] = _mm_movelh_ps(t0, t1);
  col[1] = _mm_movehl_ps(t1, t0);
  col[2] = _mm_movelh_ps(t2, t3);
  col[3] = _mm_movehl_ps(t3, t2);
}

// Run with the host's FMA instructions, the three rows of each step in one vector: a single
// precision FMA is fmadds itself (Jit64's own instruction on such a host), multiplies and adds are
// fmuls and fadds. The same vertices, results and cycles as Run.
RIDERS_SKIN_FMA void RunFma(const RegFile& r, const Plan& p, s64 budget, u8* pos_out,
                            u8* nrm_out, Result& x)
{
  const Cycles& cy = PathCycles();
  const __m128i bswap = _mm_setr_epi8(3, 2, 1, 0, 7, 6, 5, 4, 11, 10, 9, 8, 15, 14, 13, 12);
  const u32 r31 = r.gpr[31];
  u32 r6 = r.gpr[6], r7 = r.gpr[7];
  // The matrix as rows (f28-f25, f24-f21, f20-f17) and as columns (m0 m4 m8 0, ...).
  __m128 m0 = _mm_setzero_ps(), m1 = m0, m2 = m0;
  const double f16_in = r.ps[16].PS0AsDouble();
  bool carried_ok = !std::isnan(f16_in);
  for (u32 j = 0; j < 12 && carried_ok; ++j)
    carried_ok = SafeCarried(r.ps[28 - j].PS0AsDouble(), p.ftz);
  if (carried_ok)
  {
    float m[12];
    for (u32 j = 0; j < 12; ++j)
      m[j] = static_cast<float>(r.ps[28 - j].PS0AsDouble());
    m0 = _mm_loadu_ps(m);
    m1 = _mm_loadu_ps(m + 4);
    m2 = _mm_loadu_ps(m + 8);
  }
  __m128 col[4];
  Columns(m0, m1, m2, col);
  __m128 last_a1 = _mm_setzero_ps(), last_a2 = last_a1, last_b2 = last_a1;  // the last blend's
  __m128 u = _mm_setzero_ps(), n = u;
  bool set = false;
  float last_w = 0;
  const float one = p.one, k = p.k;
  const __m128 k64 = _mm_set1_ps(64.0f), lo = _mm_set1_ps(-128.0f), hi = _mm_set1_ps(127.0f);
  s64 cycles = 0;
  u32 i = 0;
  for (; i < p.n; ++i)
  {
    const u8* const t = p.table + 4 * i;
    const u32 i0 = t[0], i1 = t[1];
    const u32 a_addr = r31 + i0 * 48, b_addr = r31 + i1 * 48;
    const float w =
        static_cast<float>(static_cast<u16>((t[2] << 8) | t[3])) * (1.0f / 16384.0f);
    const float omw = one - w;
    const u8* const v = p.pos + 12 * i;
    u64 xy;
    u32 z;
    std::memcpy(&xy, v, 8);
    std::memcpy(&z, v + 8, 4);
    const __m128 pv = _mm_castsi128_ps(_mm_shuffle_epi8(
        _mm_insert_epi32(_mm_cvtsi64_si128(static_cast<s64>(xy)), static_cast<int>(z), 2), bswap));
    if (Unsafe(pv))
      break;
    u32 c = cy.common;
    bool reuse = false;
    if (a_addr == r6)
    {
      c += cy.same_a;
      if (b_addr == r7)
      {
        c += cy.same_b;
        if (!set && !carried_ok)
          break;
        reuse = static_cast<double>(w) == (set ? static_cast<double>(last_w) : f16_in);
      }
    }
    u32 cr0;
    bool blended = false;
    if (!reuse)
    {
      c += cy.check + cy.keep;
      const u8* const a = p.pal + 48 * i0;
      const __m128 a0 = LoadRow(a, bswap), a1 = LoadRow(a + 16, bswap), a2 = LoadRow(a + 32, bswap);
      if (Unsafe(_mm_or_ps(_mm_or_ps(a0, a1), a2)))
        break;
      if (omw >= k)
      {
        const u8* const b = p.pal + 48 * i1;
        const __m128 b0 = LoadRow(b, bswap), b1 = LoadRow(b + 16, bswap);
        const __m128 b2r = LoadRow(b + 32, bswap);
        if (Unsafe(_mm_or_ps(_mm_or_ps(b0, b1), b2r)))
          break;
        c += cy.blend;
        const __m128 vo = _mm_set1_ps(omw), vw = _mm_set1_ps(w);
        const __m128 b2 = _mm_mul_ps(b2r, vo);
        m0 = _mm_fmadd_ps(a0, vw, _mm_mul_ps(b0, vo));
        m1 = _mm_fmadd_ps(a1, vw, _mm_mul_ps(b1, vo));
        m2 = _mm_fmadd_ps(a2, vw, b2);
        last_a1 = a1;
        last_a2 = a2;
        last_b2 = b2;
        blended = true;
        cr0 = omw > k ? FPCC_GT : FPCC_EQ;
      }
      else
      {
        c += cy.copy;
        m0 = a0;
        m1 = a1;
        m2 = a2;
        cr0 = FPCC_LT;
      }
      Columns(m0, m1, m2, col);
      set = true;
      last_w = w;
      r6 = a_addr;
      r7 = b_addr;
    }
    else
    {
      cr0 = FPCC_EQ;
    }
    c += cy.xform;

    __m128 tv = _mm_mul_ps(col[1], _mm_shuffle_ps(pv, pv, 0x55));
    tv = _mm_fmadd_ps(col[0], _mm_shuffle_ps(pv, pv, 0x00), tv);
    tv = _mm_fmadd_ps(col[2], _mm_shuffle_ps(pv, pv, 0xAA), tv);
    const __m128i ob = _mm_shuffle_epi8(_mm_castps_si128(_mm_add_ps(col[3], tv)), bswap);
    u8* const po = pos_out + 12 * i;
    const u64 oxy = static_cast<u64>(_mm_cvtsi128_si64(ob));
    const u32 oz = static_cast<u32>(_mm_extract_epi32(ob, 2));
    std::memcpy(po, &oxy, 8);
    std::memcpy(po + 8, &oz, 4);

    const u8* const nv = p.nrm + 3 * i;
    const float nx = static_cast<float>(static_cast<s8>(nv[0])) * (1.0f / 64.0f);
    const float ny = static_cast<float>(static_cast<s8>(nv[1])) * (1.0f / 64.0f);
    const float nz = static_cast<float>(static_cast<s8>(nv[2])) * (1.0f / 64.0f);
    u = _mm_mul_ps(col[1], _mm_set1_ps(ny));
    u = _mm_fmadd_ps(col[0], _mm_set1_ps(nx), u);
    n = _mm_fmadd_ps(col[2], _mm_set1_ps(nz), u);
    // psq_st's quantizer: scale, clamp (maxss/minss order), truncate.
    const __m128 q = _mm_min_ps(_mm_max_ps(_mm_mul_ps(n, k64), lo), hi);
    const __m128i qi = _mm_cvttps_epi32(q);
    const __m128i q16 = _mm_packs_epi32(qi, qi);
    const u32 bytes = static_cast<u32>(_mm_cvtsi128_si32(_mm_packs_epi16(q16, q16)));
    u8* const no = nrm_out + 3 * i;
    no[0] = static_cast<u8>(bytes);
    no[1] = static_cast<u8>(bytes >> 8);
    no[2] = static_cast<u8>(bytes >> 16);

    cycles += c;
    x.r0 = i1 * 48;
    x.r3 = a_addr;
    x.r5 = b_addr;
    x.cr0 = cr0;
    x.w = w;
    x.one_minus_w = omw;
    x.last_blended = blended;
    x.blended |= blended;
    x.nx = nx;
    x.nz = nz;
    if (cycles >= budget)
    {
      ++i;
      x.ended = true;
      break;
    }
  }
  x.done = i;
  x.cycles = static_cast<u32>(cycles);
  x.r6 = r6;
  x.r7 = r7;
  x.matrix_set = set;
  if (set)
  {
    _mm_storeu_ps(x.m, m0);
    _mm_storeu_ps(x.m + 4, m1);
    _mm_storeu_ps(x.m + 8, m2);
    x.f16 = last_w;
  }
  if (x.blended)
  {
    float a1f[4], a2f[4], b2f[4];
    _mm_storeu_ps(a1f, last_a1);
    _mm_storeu_ps(a2f, last_a2);
    _mm_storeu_ps(b2f, last_b2);
    x.a7 = a1f[3];
    x.a8 = a2f[0];
    x.a9 = a2f[1];
    x.a10 = a2f[2];
    x.b8 = b2f[0];
    x.b9 = b2f[1];
    x.b10 = b2f[2];
    x.b11 = b2f[3];
  }
  float uf[4], nf[4];
  _mm_storeu_ps(uf, u);
  _mm_storeu_ps(nf, n);
  x.f2 = uf[0];
  x.f1 = uf[1];
  x.f0 = uf[2];
  x.f31 = nf[0];
  x.f30 = nf[1];
  x.f29 = nf[2];
}
#endif

// Run on the host's FMA instructions where it has them (the same bits either way).
void RunAny(const RegFile& r, const Plan& p, s64 budget, u8* pos_out, u8* nrm_out, Result& x)
{
#if defined(_M_X86_64)
  static const bool fma = cpu_info.bFMA && cpu_info.bSSE4_1 && cpu_info.bSSSE3 &&
                          !std::getenv("PPR_RIDERS_SKIN_SCALAR");
  // RunFma checks only the magnitude (SafeBits with ANY_BIT): FPSCR[NI]'s rule.
  if (fma && p.ftz)
  {
    RunFma(r, p, budget, pos_out, nrm_out, x);
    return;
  }
#endif
  Run(r, p, budget, pos_out, nrm_out, x);
}

void Fill(PowerPC::PairedSingle& ps, float f)
{
  ps.SetBoth(static_cast<double>(f), static_cast<double>(f));
}

// The registers as the guest's code leaves them after the run's vertices.
void Apply(RegFile& r, const Result& x, bool fprf_on)
{
  const u32 d = x.done;
  r.gpr[0] = x.r0;
  r.gpr[3] = x.r3;
  r.gpr[5] = x.r5;
  r.gpr[6] = x.r6;
  r.gpr[7] = x.r7;
  r.gpr[8] += 4 * d;
  r.gpr[9] += 3 * d;
  r.gpr[10] += 3 * d;
  r.gpr[26] += 12 * d;
  r.gpr[27] += 12 * d;
  r.ctr -= d;
  Fill(r.ps[0], x.f0);
  Fill(r.ps[1], x.f1);
  Fill(r.ps[2], x.f2);
  r.ps[3].SetBoth(static_cast<double>(x.nx), 1.0);
  r.ps[4].SetBoth(static_cast<double>(x.nz), 1.0);
  r.ps[9].SetBoth(static_cast<double>(x.w), 1.0);
  Fill(r.ps[10], x.last_blended ? x.b11 : x.one_minus_w);
  if (x.blended)
  {
    Fill(r.ps[5], x.a10);
    Fill(r.ps[6], x.a9);
    Fill(r.ps[7], x.a8);
    Fill(r.ps[11], x.a7);
    Fill(r.ps[12], x.b10);
    Fill(r.ps[13], x.b9);
    r.ps[16].SetPS1(static_cast<double>(x.b8));
  }
  if (x.matrix_set)
  {
    r.ps[16].SetPS0(static_cast<double>(x.f16));
    for (u32 j = 0; j < 12; ++j)
      Fill(r.ps[28 - j], x.m[j]);
  }
  Fill(r.ps[29], x.f29);
  Fill(r.ps[30], x.f30);
  Fill(r.ps[31], x.f31);
  r.cr0 = x.cr0;
  // With Core.FPRF on (every session), the last float instruction, fmadds f29, sets all of FPRF.
  // Without it Jit64 leaves FPSCR alone, compares too.
  if (fprf_on)
    r.fpscr = (r.fpscr & ~FPRF_MASK) | (Common::ClassifyFloat(x.f29) << FPRF_SHIFT);
}

// The replaced instruction, lbz r3, 0(r8), and on with the guest's code. (A mod that changed it
// gets its own instruction run by the interpreter.)
void RunGuest(const Core::CPUThreadGuard& guard, PowerPC::PowerPCState& ppc)
{
  const u32 word = PowerPC::MMU::HostRead<u32>(guard, LOOP);
  if (word == LBZ_R3_0_R8) [[likely]]
  {
    ppc.gpr[3] = PowerPC::MMU::HostRead<u8>(guard, ppc.gpr[8]);
    ppc.npc = LOOP + 4;
    return;
  }
  ppc.pc = LOOP;
  ppc.npc = LOOP + 4;
  Interpreter::RunInterpreterOp(guard.GetSystem().GetInterpreter(), UGeckoInstruction{word});
}

// The check mode: at the loop top, this run on copies; at the loop's end, the guest's registers
// and outputs compared with it.
struct Check
{
  bool armed = false;
  u32 sp = 0;
  u32 pos_addr = 0, nrm_addr = 0;
  u32 n = 0;
  u64 ticks = 0;
  u32 cycles = 0;
  u32 srr0 = 0, srr1 = 0;
  RegFile expect{};
  std::vector<u8> pos, nrm;
  u64 calls = 0, compared = 0, differed = 0, partial = 0, vertices = 0, interrupted = 0;
  u64 guest_ticks = 0, native_cycles = 0;
};
Check s_check;

bool FprfOn()
{
  return Config::Get(Config::MAIN_FPRF);
}

void ArmCheck(Core::System& system, const PowerPC::PowerPCState& ppc)
{
  ++s_check.calls;
  const RegFile r = LoadRegs(ppc);
  Plan p;
  if (!MakePlan(system.GetMemory(), r, r.ctr, p))
    return;
  s_check.pos.assign(12ull * p.n, 0);
  s_check.nrm.assign(3ull * p.n, 0);
  Result x;
  RunAny(r, p, std::numeric_limits<s64>::max(), s_check.pos.data(), s_check.nrm.data(), x);
  if (x.done != r.ctr)
  {
    ++s_check.partial;
    return;
  }
  s_check.expect = r;
  Apply(s_check.expect, x, FprfOn());
  s_check.n = x.done;
  s_check.cycles = x.cycles;
  s_check.pos_addr = r.gpr[26];
  s_check.nrm_addr = r.gpr[10];
  s_check.sp = r.gpr[1];
  s_check.ticks = system.GetCoreTiming().GetTicks();
  s_check.srr0 = ppc.spr[SPR_SRR0];
  s_check.srr1 = ppc.spr[SPR_SRR1];
  s_check.armed = true;
}

void FinishCheck(Core::System& system, const PowerPC::PowerPCState& ppc)
{
  s_check.armed = false;
  ++s_check.compared;
  s_check.vertices += s_check.n;
  s_check.guest_ticks += system.GetCoreTiming().GetTicks() - s_check.ticks;
  s_check.native_cycles += s_check.cycles;
  const RegFile g = LoadRegs(ppc);
  const RegFile& e = s_check.expect;
  // An exception taken during the guest's loop (or between its last vertex and here): the OS's
  // FPU context switch restores only ps0 of the registers, so ps1 is compared only without one.
  const bool interrupted =
      ppc.spr[SPR_SRR0] != s_check.srr0 || ppc.spr[SPR_SRR1] != s_check.srr1;
  s_check.interrupted += interrupted;
  std::string bad;
  for (u32 i = 0; i < 32; ++i)
  {
    if (g.gpr[i] != e.gpr[i])
      bad += fmt::format(" r{}={:08x}/{:08x}", i, g.gpr[i], e.gpr[i]);
    if (g.ps[i].PS0AsU64() != e.ps[i].PS0AsU64() ||
        (!interrupted && g.ps[i].PS1AsU64() != e.ps[i].PS1AsU64()))
    {
      bad += fmt::format(" f{}={:016x},{:016x}/{:016x},{:016x}", i, g.ps[i].PS0AsU64(),
                         g.ps[i].PS1AsU64(), e.ps[i].PS0AsU64(), e.ps[i].PS1AsU64());
    }
  }
  if (g.ctr != e.ctr)
    bad += fmt::format(" ctr={}/{}", g.ctr, e.ctr);
  if (g.cr0 != e.cr0)
    bad += fmt::format(" cr0={:x}/{:x}", g.cr0, e.cr0);
  if (g.fpscr != e.fpscr)
    bad += fmt::format(" fpscr={:08x}/{:08x}", g.fpscr, e.fpscr);
  auto& memory = system.GetMemory();
  const u8* const pos = HostRange(memory, s_check.pos_addr, s_check.pos.size());
  const u8* const nrm = HostRange(memory, s_check.nrm_addr, s_check.nrm.size());
  u32 bad_bytes = 0;
  if (pos && nrm)
  {
    for (size_t i = 0; i < s_check.pos.size(); ++i)
      bad_bytes += pos[i] != s_check.pos[i];
    for (size_t i = 0; i < s_check.nrm.size(); ++i)
      bad_bytes += nrm[i] != s_check.nrm[i];
  }
  if (bad_bytes)
    bad += fmt::format(" {} output bytes", bad_bytes);
  if (!bad.empty())
  {
    ++s_check.differed;
    WARN_LOG_FMT(CORE,
                 "riders skin check: call {} ({} vertices{}) differs (guest/native):{}",
                 s_check.calls, s_check.n, interrupted ? ", an exception" : "", bad);
  }
  if (s_check.compared % 2000 == 0 || s_check.compared == 1 || s_check.compared == 100)
  {
    WARN_LOG_FMT(CORE,
                 "riders skin check: {} calls, {} compared ({} vertices, {} with an exception), {} "
                 "differed, {} not whole; guest {} ticks, native charge {} cycles",
                 s_check.calls, s_check.compared, s_check.vertices, s_check.interrupted,
                 s_check.differed, s_check.partial, s_check.guest_ticks, s_check.native_cycles);
  }
}

}  // namespace

void SkinLoopHook(const Core::CPUThreadGuard& guard)
{
  auto& system = guard.GetSystem();
  auto& ppc = system.GetPPCState();
  const Mode mode = GetMode();
  if (mode == Mode::Check)
  {
    // A call's first vertex (r6 and r7 are 0 until a vertex sets a matrix).
    if (!s_check.armed && ppc.gpr[6] == 0 && ppc.gpr[7] == 0)
      ArmCheck(system, ppc);
    RunGuest(guard, ppc);
    return;
  }
  if (mode == Mode::Native)
  {
    RegFile r = LoadRegs(ppc);
    // At least one vertex; then until the slice is spent, where the guest's blocks would give
    // CoreTiming its turn.
    const Cycles& cy = PathCycles();
    const s64 budget = std::max<s64>(ppc.downcount, 1);
    const u32 window = static_cast<u32>(
        std::min<s64>(budget / (cy.common + cy.xform) + 1, std::numeric_limits<u32>::max()));
    Plan p;
    if (MakePlan(system.GetMemory(), r, window, p))
    {
      const u32 pos_addr = r.gpr[26], nrm_addr = r.gpr[10];
      Result x;
      RunAny(r, p, budget, p.pos_out, p.nrm_out, x);
      if (x.done != 0)
      {
        // As the JIT's stores do: the rollback dirty bitmap (and the session's write log or watch,
        // as ranges).
        auto& memory = system.GetMemory();
        memory.MarkRangeDirty(pos_addr, 12 * x.done);
        memory.MarkRangeDirty(nrm_addr, 3 * x.done);
        Apply(r, x, FprfOn());
        StoreRegs(ppc, r);
        ppc.downcount -= static_cast<int>(x.cycles);
        if (r.ctr == 0)
        {
          ppc.npc = LOOP_END;
          return;
        }
        if (x.ended)
        {
          ppc.npc = LOOP;
          return;
        }
        // Stopped before a vertex it can't run: the guest's code runs that one.
      }
    }
  }
  RunGuest(guard, ppc);
}

void SkinLoopEndHook(const Core::CPUThreadGuard& guard)
{
  auto& system = guard.GetSystem();
  const auto& ppc = system.GetPPCState();
  if (s_check.armed && ppc.gpr[1] == s_check.sp)
    FinishCheck(system, ppc);
}

u32 LoopAddress()
{
  return LOOP;
}

u32 LoopEndAddress()
{
  return LOOP_END;
}

bool CheckMode()
{
  return GetMode() == Mode::Check;
}
}  // namespace HLE_RidersSkin
