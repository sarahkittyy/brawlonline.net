/* eslint-disable */
// JavaScript's own conversions the port's results depend on (src/js.rs).
import { emit, rng } from "./_support";

const random = rng(7);
const numbers: number[] = [
  0, -0, 1, -1, 2, 9, 10, 112, 0x70, 0.5, -0.5, 1.5, 2.5, -2.5, 0.1, 0.2, 0.1 + 0.2, 1 / 3, 100, 1e20, 1e21, 1.5e21, 123456789012345680000, 1e-6,
  1e-7, 1.5e-7, 0.000001234, 123.456, 2 ** 31, 2 ** 32, 2 ** 53, 2 ** 53 + 2, -(2 ** 53), 5e-324, 1.7976931348623157e308, NaN, Infinity,
  -Infinity, 20, 760, 220, 16 / 9, 0.005, 0.994, 1e300, 4.35, 0.000035, 25, 1e2, 12345.6789e-10,
];
for (let i = 0; i < 300; i++) {
  const kind = Math.floor(random() * 4);
  numbers.push(
    kind === 0
      ? Math.floor(random() * 2000) - 1000
      : kind === 1
      ? (random() - 0.5) * 10 ** Math.floor(random() * 40 - 20)
      : kind === 2
      ? Math.floor(random() * 1e6) / 2 ** Math.floor(random() * 6)
      : random() * 2 ** Math.floor(random() * 80),
  );
}
const strings = [
  "", " ", "0", "1", "-1", "+1", "  2  ", "\t3\n", "\uFEFF4", "\u00A05", "\u00856", "1.5", ".5", "5.", "-.5", "1e3", "1E3", "1e+3", "1e-3", "1e", "e3",
  "1.e2", ".e2", "0x10", "0X1f", "-0x10", "0b101", "0o17", "0x", "0b2", "Infinity", "-Infinity", "+Infinity", "infinity", "inf", "nan", "NaN", "1_000",
  "12abc", "abc", "--1", "+-1", "1 2", "00012", "-0", "1e400", "-1e400", "1e-400", "9007199254740993", "0.1", "-3", "-4", "8", "9", "2.0", "True",
  "0x1fffffffffffff", "0xffffffffffffffffffffffffffffffffffff", "٣", "１",
];
const dates = [
  "2026-10-10T12:00:00Z", "2026-10-10T12:00:00.000Z", "2026-10-10T12:00:00.123Z", "2026-10-10T12:00:00.1Z", "2026-10-10T12:00:00.123456Z",
  "2026-10-10T12:00Z", "2026-10-10T12:00:00+02:00", "2026-10-10T12:00:00-05:30", "2026-10-10", "2026-10", "2026", "2026-02-30T00:00:00Z",
  "2026-13-01", "2026-00-01", "2026-10-32", "2026-10-10T24:00:00Z", "2026-10-10T24:00:01Z", "2026-10-10T25:00:00Z", "2026-10-10T12:60:00Z",
  "2026-10-10T12:00:60Z", "+002026-10-10T12:00:00Z", "-000001-01-01T00:00:00Z", "-000000-01-01T00:00:00Z", "", "not a date", "2026-10-10T12:00:00",
  "2026-10-10T12:00", "1970-01-01T00:00:00Z", "1969-12-31T23:59:59.999Z", "0001-01-01T00:00:00Z", "9999-12-31T23:59:59.999Z", "2026-10-10T12:00:00.Z",
  "2026-10-10T12:00:00z", "2026-10-10t12:00:00Z", " 2026-10-10T12:00:00Z", "2026-10-10T12:00:00Z ", "2024-02-29T00:00:00Z", "2100-02-29T00:00:00Z",
  "2026-10-10T12:00:00+0200", "2026-10-10T12:00:00+24:00", "2026-1-1", "20261010", "2026-10-10T1:00:00Z",
];
const times = [0, 1, 999, 1000, 1791633600000, 1791633600123, -1, -86400000, 253402300799999, 951782400000, 1709164800000, 4107542400000];
const trims = ["", " a ", "\ta\n", "\uFEFFa\uFEFF", "\u00A0a\u00A0", "\u0085a\u0085", "\u2028a\u2029", "\u3000a", "\u200Ba", "\u180Ea", "a b", "\u1680a\u202F\u205F"];

emit({
  // Date.parse's answers for a local time depend on the PC's time zone: those inputs are compared
  // as wall time by the test (see `local`).
  offsetNote: "local: Date.parse(text) + offset of that instant = the wall time as UTC",
  numberToString: numbers.map((x) => ({ x, bits: Buffer.from(new Float64Array([x]).buffer).toString("hex"), out: String(x), json: JSON.stringify(x) })),
  stringToNumber: strings.map((s) => ({ s, out: Number(s), bits: Buffer.from(new Float64Array([Number(s)]).buffer).toString("hex") })),
  dateParse: dates.map((s) => {
    const out = Date.parse(s);
    const local = /T\d\d:\d\d(:\d\d(\.\d+)?)?$/.test(s) && Number.isFinite(out);
    return { s, out: local ? out - new Date(out).getTimezoneOffset() * 60000 : out, local };
  }),
  toISOString: times.map((t) => ({ t, out: new Date(t).toISOString() })),
  trim: trims.map((s) => ({ s, out: s.trim() })),
  round: numbers.filter((x) => Math.abs(x) < 1e15).map((x) => ({ bits: Buffer.from(new Float64Array([x]).buffer).toString("hex"), out: Math.round(x) })),
});
