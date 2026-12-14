/**
 * Reference answers for tests/network.rs: main/traceroute.ts, main/network_report.ts, and the
 * packages main/network_diagnostics.ts uses (stun, @xmcl/nat-api, network-default-gateway). Nothing
 * leaves this PC: the packages' sockets are stand-ins and the router is a server on 127.0.0.1.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/main/tests/golden/network.golden.ts > src-tauri/crates/main/tests/golden/network.json
 */
import { NatType, Presence } from "@common/types";
import dgram from "dgram";
import { EventEmitter } from "events";
import net from "net";
import os from "os";
import path from "path";
import { pathToFileURL } from "url";

import type { NetworkDiagnostics } from "../../../../../src/main/network_report";
import { networkReportText } from "../../../../../src/main/network_report";
import { traceCommands, TRACEPATH, TRACEROUTE, TRACERT } from "../../../../../src/main/traceroute";

// A fixed sequence of numbers (mulberry32).
function random(seed: number) {
  let a = seed;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const esmImport = new Function("s", "return import(s)") as (s: string) => Promise<any>;
const nodeModules = path.resolve(__dirname, "../../../../../node_modules");

function tracerouteCases() {
  const rand = random(11);
  const lines = [
    "traceroute to 203.0.113.7 (203.0.113.7), 30 hops max, 60 byte packets",
    " 1  192.168.1.1  0.512 ms",
    " 2  *",
    " 3  203.0.113.7  9.871 ms",
    "10  100.64.0.1  12.5 ms",
    " 4  2001:db8::1  3.1 ms",
    " 5  host.example  3 ms",
    " 6  10.0.0.1  3.1ms",
    " 7 *",
    "8\t10.0.0.1\t1.0\tms",
    "\u00a09\u3000192.0.2.1\u20283.5 ms",
    "\ufeff 9  192.0.2.1  3.5 ms",
    "٣  192.0.2.1  3.5 ms",
    "Tracing route to 203.0.113.7 over a maximum of 30 hops",
    "",
    "  1    <1 ms    <1 ms    <1 ms  192.168.1.1",
    "  2     *        *        *     Request timed out.",
    "  3    10 ms     9 ms     9 ms  203.0.113.7",
    " 12   110 ms   109 ms     *     203.0.113.7",
    "  4    <1 ms",
    "  4    <<1 ms",
    "  5    1ms",
    "Trace complete.",
    "  1     1 ms     1 ms    <1 мс  192.168.1.1",
    "  1    <1 мс    <1 мс    <1 мс  192.168.1.1",
    " 1?: [LOCALHOST]                      pmtu 1500",
    " 1:  192.168.1.1                                           0.517ms",
    " 2:  no reply",
    " 3:  203.0.113.7                                           9.112ms reached",
    "     Resume: pmtu 1500 hops 3 back 3",
    " 1?:  x",
    " 1??: x",
    " 1: [LOCALHOST]",
    " 1:  [LOCALHOST",
    " 1:   [localhost]",
    " 1:x",
    " 1: ",
    " 1:\t\u00a0[LOCALHOST] x",
    " 1:\t\u00a0x",
    "0:  x",
    "007:  x",
    "99999999999999999999999:  x",
    "1e3:  x",
    " 1  * * *",
    "-1  *",
    "1.5  *",
  ];
  const alphabet = [
    " ",
    " ",
    "  ",
    "\t",
    "1",
    "2",
    "30",
    "*",
    "<",
    "ms",
    ":",
    "?",
    "[LOCALHOST]",
    "192.168.1.1",
    "0.5",
    "x",
    ".",
    "\r",
  ];
  for (let i = 0; i < 400; i++) {
    let line = "";
    const n = 1 + Math.floor(rand() * 8);
    for (let k = 0; k < n; k++) {
      line += alphabet[Math.floor(rand() * alphabet.length)];
    }
    lines.push(line);
  }
  const addresses = [
    "203.0.113.7",
    "2001:db8::1",
    "::1",
    "-f; rm",
    "1.2.3.4 ",
    "01.2.3.4",
    "256.1.1.1",
    "1.2.3",
    "::ffff:1.2.3.4",
    "fe80::1%eth0",
    "1::2::3",
    "",
    "a",
    "1.2.3.4.5",
    "0.0.0.0",
    ":::",
    "::",
    "1:2:3:4:5:6:7:8",
    "1:2:3:4:5:6:7:8:9",
    "1:2:3:4:5:6:1.2.3.4",
    "FE80::A",
    "g::1",
    "1.2.3.04",
  ];
  return {
    lines: lines.map((line) => [line, TRACEROUTE.hopOf(line), TRACERT.hopOf(line), TRACEPATH.hopOf(line)]),
    args: [TRACEROUTE, TRACERT, TRACEPATH].map((t) => ({ command: t.command, args: t.args("203.0.113.7") })),
    commands: Object.fromEntries(
      ["linux", "darwin", "win32"].map((p) => [p, traceCommands(p as NodeJS.Platform).map((t) => t.command)]),
    ),
    isIp: addresses.map((a) => [a, net.isIP(a)]),
  };
}

function reportCases() {
  const cases: { diagnostics: Partial<NetworkDiagnostics> | null; error?: string; text: string }[] = [];
  const add = (diagnostics: Partial<NetworkDiagnostics> | null, error?: unknown) =>
    cases.push({
      diagnostics,
      error: error === undefined ? undefined : error instanceof Error ? error.message : String(error),
      text: networkReportText(diagnostics, error),
    });
  add(null);
  add({});
  add(null, new Error("getaddrinfo ENOTFOUND stun.l.google.com"));
  add(null, "a text");
  add({ address: "1.2.3.4" }, new Error(""));
  const presences = Object.values(Presence);
  const natTypes = Object.values(NatType);
  const rand = random(5);
  const pick = <T>(list: T[]) => list[Math.floor(rand() * list.length)];
  for (const natType of natTypes) {
    for (const cgnat of presences) {
      for (const upnp of presences) {
        for (const natpmp of presences) {
          add({ address: pick(["109.55.79.131", "", "2001:db8::7"]), cgnat, natType, portMapping: { upnp, natpmp } });
        }
      }
    }
  }
  for (let i = 0; i < 60; i++) {
    const d: Partial<NetworkDiagnostics> = {};
    if (rand() < 0.6) {
      d.address = pick(["109.55.79.131", ""]);
    }
    if (rand() < 0.6) {
      d.natType = pick(natTypes);
    }
    if (rand() < 0.5) {
      d.cgnat = pick(presences);
    }
    if (rand() < 0.5) {
      d.portMapping = { upnp: pick(presences), natpmp: pick(presences) };
    }
    add(d);
  }
  return cases;
}

function stunCases() {
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const stun = require("stun");
  const rand = random(23);
  const transaction = Buffer.from("0102030405060708090a0b0c", "hex");
  const request = stun.createMessage(stun.constants.STUN_BINDING_REQUEST, transaction);
  const attribute = (type: number, value: Buffer) => {
    const head = Buffer.alloc(4);
    head.writeUInt16BE(type, 0);
    head.writeUInt16BE(value.length, 2);
    return Buffer.concat([head, value, Buffer.alloc((4 - (value.length % 4)) % 4)]);
  };
  const message = (type: number, attributes: Buffer[], cookie = 0x2112a442, tid = transaction, length?: number) => {
    const body = Buffer.concat(attributes);
    const head = Buffer.alloc(8);
    head.writeUInt16BE(type, 0);
    head.writeUInt16BE(length ?? body.length, 2);
    head.writeUInt32BE(cookie, 4);
    return Buffer.concat([head, tid, body]);
  };
  const xorV4 = Buffer.from(
    "0001" +
      (0x2f51 ^ 0x2112).toString(16).padStart(4, "0") +
      ((0x6d374f83 ^ 0x2112a442) >>> 0).toString(16).padStart(8, "0"),
    "hex",
  );
  const v6 = Buffer.concat([Buffer.from("00021234", "hex"), Buffer.from("20010db8000000000000000000000001", "hex")]);
  const buffers: Buffer[] = [
    message(0x0101, [attribute(0x0020, xorV4)]),
    message(0x0101, [attribute(0x0001, Buffer.from("00012f516d374f83", "hex")), attribute(0x0020, xorV4)]),
    message(0x0101, [
      attribute(0x8022, Buffer.from("a test server")),
      attribute(0x0020, xorV4),
      attribute(0x8028, Buffer.from("01020304", "hex")),
    ]),
    message(0x0101, [attribute(0x0020, v6)]),
    message(0x0101, [attribute(0x0001, v6)]),
    message(0x0101, []),
    message(0x0101, [attribute(0x0001, Buffer.from("00012f516d374f83", "hex"))]),
    message(0x0111, [attribute(0x0009, Buffer.concat([Buffer.from("00000401", "hex"), Buffer.from("Unauthorized")]))]),
    message(0x0101, [attribute(0x0020, xorV4)], 0x12345678),
    message(0x0101, [attribute(0x0020, xorV4)], 0x2112a442, Buffer.from("ffffffffffffffffffffffff", "hex")),
    message(0x0101, [attribute(0x0020, xorV4)], 0x2112a442, transaction, 4),
    message(0x0101, [attribute(0x0020, xorV4)], 0x2112a442, transaction, 40),
    message(0x0101, [attribute(0x0020, xorV4)], 0x2112a442, transaction, 11),
    message(0x0101, [attribute(0x0020, xorV4.subarray(0, 4))]),
    message(0x0101, [attribute(0x0020, Buffer.from("00030000" + "00000000", "hex"))]),
    message(0x0101, [attribute(0x0020, Buffer.alloc(0))]),
    message(0x0101, [attribute(0x0020, xorV4), attribute(0x0020, v6)]),
    message(0x0101, [attribute(0x7777, Buffer.from("abc")), attribute(0x0020, xorV4)]),
    message(0x0101, [
      attribute(0x0006, Buffer.from("user")),
      attribute(0x0014, Buffer.from("realm")),
      attribute(0x0015, Buffer.from("nonce")),
      attribute(0x0020, xorV4),
    ]),
    message(0x0101, [attribute(0x0008, Buffer.alloc(20, 7)), attribute(0x0020, xorV4)]),
    message(0x0101, [
      attribute(0x0024, Buffer.from("00000001", "hex")),
      attribute(0x0025, Buffer.alloc(0)),
      attribute(0x8029, Buffer.alloc(8, 1)),
      attribute(0x802a, Buffer.alloc(8, 2)),
      attribute(0x0020, xorV4),
    ]),
    message(0x0101, [
      attribute(0x000a, Buffer.from("00200001", "hex")),
      attribute(0x8023, Buffer.from("00012f516d374f83", "hex")),
      attribute(0x0020, xorV4),
    ]),
    message(0x0001, []),
    message(0x4101, [attribute(0x0020, xorV4)]),
    Buffer.alloc(0),
    Buffer.alloc(19, 1),
    Buffer.alloc(20, 0),
    Buffer.from("not a stun message at all, just some text"),
  ];
  const base = buffers[2];
  for (let i = 0; i < 300; i++) {
    const b = Buffer.from(buffers[Math.floor(rand() * 22)]);
    const how = rand();
    if (how < 0.4 && b.length > 0) {
      b[Math.floor(rand() * b.length)] = Math.floor(rand() * 256);
      buffers.push(b);
    } else if (how < 0.7) {
      buffers.push(b.subarray(0, Math.floor(rand() * (b.length + 1))));
    } else {
      const c = Buffer.from(base);
      for (let k = 0; k < 3; k++) {
        c[20 + Math.floor(rand() * (c.length - 20))] = Math.floor(rand() * 256);
      }
      buffers.push(c);
    }
  }
  return {
    request: { transaction: transaction.toString("hex"), bytes: stun.encode(request).toString("hex") },
    decode: buffers.map((buffer) => {
      try {
        const m = stun.decode(buffer);
        let xor: unknown;
        try {
          xor = m.getXorAddress() ?? null;
        } catch (err) {
          xor = { threw: String(err) };
        }
        return {
          hex: buffer.toString("hex"),
          type: m.type,
          transaction: Buffer.from(m.transactionId).toString("hex"),
          xor,
        };
      } catch (err) {
        return { hex: buffer.toString("hex"), error: true };
      }
    }),
  };
}

class FakeSocket extends EventEmitter {
  sent: { hex: string; port: number; address: string }[] = [];
  bound: { port?: number; address?: string } = {};
  constructor(public options: unknown) {
    super();
  }
  bind(port?: number, address?: string) {
    this.bound = { port, address };
    setImmediate(() => this.emit("listening"));
  }
  address() {
    return { address: this.bound.address ?? "0.0.0.0", family: "IPv4", port: this.bound.port || 50000 };
  }
  send(buffer: Buffer, offset: number, length: number, port: number, address: string) {
    this.sent.push({ hex: buffer.subarray(offset, offset + length).toString("hex"), port, address });
  }
  close() {
    this.emit("close");
  }
}

const settle = <T>(promise: Promise<T>, ms: number): Promise<string> =>
  Promise.race([
    promise.then(
      () => "resolved",
      (err) => "rejected: " + (err instanceof Error ? err.message : String(err)),
    ),
    new Promise<string>((resolve) => setTimeout(() => resolve("pending"), ms)),
  ]);

const DEVICE = "urn:schemas-upnp-org:device:InternetGatewayDevice:1";
const WANIP = "urn:schemas-upnp-org:service:WANIPConnection:1";

function description(services: { type: string; control?: string; scpd?: string }[], nested = true) {
  const list = services
    .map(
      (s) =>
        `<service><serviceType>${s.type}</serviceType><serviceId>urn:upnp-org:serviceId:x</serviceId>` +
        (s.control === undefined ? "" : `<controlURL>${s.control}</controlURL>`) +
        (s.scpd === undefined ? "" : `<SCPDURL>${s.scpd}</SCPDURL>`) +
        `</service>`,
    )
    .join("");
  const inner = `<serviceList>${list}</serviceList>`;
  const device = nested
    ? `<device><deviceType>${DEVICE}</deviceType><friendlyName>A &amp; B router</friendlyName><serviceList><service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/ctl/L3F</controlURL><SCPDURL>/L3F.xml</SCPDURL></service></serviceList><deviceList><device><deviceType>urn:schemas-upnp-org:device:WANDevice:1</deviceType><deviceList><device><deviceType>urn:schemas-upnp-org:device:WANConnectionDevice:1</deviceType>${inner}</device></deviceList></device></deviceList></device>`
    : `<device>${inner}</device>`;
  return `<?xml version="1.0"?>\n<root xmlns="urn:schemas-upnp-org:device-1-0"><specVersion><major>1</major><minor>0</minor></specVersion>${device}</root>`;
}

const soapAnswer = (inner: string, prefix = "s") =>
  `<?xml version="1.0"?>\r\n<${prefix}:Envelope xmlns:${prefix}="http://schemas.xmlsoap.org/soap/envelope/" ${prefix}:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><${prefix}:Body>${inner}</${prefix}:Body></${prefix}:Envelope>\r\n`;
const ipAnswer = `<u:GetExternalIPAddressResponse xmlns:u="${WANIP}"><NewExternalIPAddress>109.55.79.131</NewExternalIPAddress></u:GetExternalIPAddressResponse>`;

const http = (status: string, body: string, headers: string[] = []) =>
  `HTTP/1.1 ${status}\r\n${["Content-Type: text/xml", `Content-Length: ${Buffer.byteLength(body)}`, ...headers].join(
    "\r\n",
  )}\r\n\r\n${body}`;
const chunked = (body: string) =>
  `HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n${Buffer.byteLength(body.slice(0, 10)).toString(
    16,
  )}\r\n${body.slice(0, 10)}\r\n${Buffer.byteLength(body.slice(10)).toString(16)}\r\n${body.slice(10)}\r\n0\r\n\r\n`;

type UpnpCase = { name: string; ssdp: string[]; get?: string; post?: string };

function upnpCaseList(): UpnpCase[] {
  const answer = (headers: string[], first = "HTTP/1.1 200 OK") => [first, ...headers, "", ""].join("\r\n");
  const std = (location = "http://127.0.0.1:%PRT%/rootDesc.xml", st = DEVICE) =>
    answer([
      "CACHE-CONTROL: max-age=120",
      `ST: ${st}`,
      "USN: uuid:1::" + st,
      "EXT:",
      "SERVER: a router",
      `LOCATION: ${location}`,
    ]);
  const okDesc = http("200 OK", description([{ type: WANIP, control: "/ctl/IPConn", scpd: "/WANIPCn.xml" }]));
  const okSoap = http("200 OK", soapAnswer(ipAnswer));
  const withDesc = (name: string, desc: string, post = okSoap): UpnpCase => ({ name, ssdp: [std()], get: desc, post });
  const withServices = (name: string, services: { type: string; control?: string; scpd?: string }[], nested = true) =>
    withDesc(name, http("200 OK", description(services, nested)));
  const withSoap = (name: string, post: string): UpnpCase => ({ name, ssdp: [std()], get: okDesc, post });
  return [
    { name: "a gateway", ssdp: [std()], get: okDesc, post: okSoap },
    {
      name: "a path with a query",
      ssdp: [std("http://127.0.0.1:%PRT%/desc/root.xml?a=1&b=%20c")],
      get: okDesc,
      post: okSoap,
    },
    { name: "no path", ssdp: [std("http://127.0.0.1:%PRT%")], get: okDesc, post: okSoap },
    { name: "localhost by name", ssdp: [std("http://localhost:%PRT%/rootDesc.xml")], get: okDesc, post: okSoap },
    {
      name: "lower case headers, no space",
      ssdp: [answer([`st:${DEVICE}`, "location:http://127.0.0.1:%PRT%/x"])],
      get: okDesc,
      post: okSoap,
    },
    {
      name: "spaces around the colon",
      ssdp: [answer([`ST  :   ${DEVICE}`, "Location \t:\t http://127.0.0.1:%PRT%/x  "])],
      get: okDesc,
      post: okSoap,
    },
    {
      name: "a NOTIFY",
      ssdp: [answer([`ST: ${DEVICE}`, "LOCATION: http://127.0.0.1:%PRT%/x"], "NOTIFY * HTTP/1.1")],
      get: okDesc,
      post: okSoap,
    },
    { name: "HTTP on a later line", ssdp: ["junk\n" + std()], get: okDesc, post: okSoap },
    {
      name: "no HTTP line",
      ssdp: [answer([`ST: ${DEVICE}`, "LOCATION: http://127.0.0.1:%PRT%/x"], "M-SEARCH * HTTP/1.1")],
    },
    { name: "lines ended by LF only", ssdp: [std().replace(/\r\n/g, "\n")] },
    { name: "another device type", ssdp: [std(undefined, "urn:schemas-upnp-org:device:MediaRenderer:1")] },
    { name: "the type with a trailing space", ssdp: [std(undefined, DEVICE + " ")] },
    {
      name: "another type, then the gateway",
      ssdp: [std(undefined, "upnp:rootdevice"), std()],
      get: okDesc,
      post: okSoap,
    },
    {
      name: "st twice, the last one counts",
      ssdp: [answer([`ST: ${DEVICE}`, "ST: other", "LOCATION: http://127.0.0.1:%PRT%/x"])],
    },
    {
      name: "st twice, the gateway last",
      ssdp: [answer(["ST: other", `ST: ${DEVICE}`, "LOCATION: http://127.0.0.1:%PRT%/x"])],
      get: okDesc,
      post: okSoap,
    },
    { name: "no location", ssdp: [answer([`ST: ${DEVICE}`])] },
    { name: "a location that is no address", ssdp: [std("rootDesc.xml")] },
    { name: "an ftp location", ssdp: [std("ftp://127.0.0.1:%PRT%/rootDesc.xml")] },
    { name: "empty st", ssdp: [answer(["ST:", "LOCATION: http://127.0.0.1:%PRT%/x"])] },
    { name: "not found", ssdp: [std()], get: http("404 Not Found", "nothing") },
    {
      name: "chunked description",
      ssdp: [std()],
      get: chunked(description([{ type: WANIP, control: "/ctl/IPConn", scpd: "/WANIPCn.xml" }])),
      post: okSoap,
    },
    withDesc(
      "connection close",
      http("200 OK", description([{ type: WANIP, control: "/c", scpd: "/s" }]), ["Connection: close"]),
    ),
    withDesc(
      "keep-alive hint",
      http("200 OK", description([{ type: WANIP, control: "/c", scpd: "/s" }]), ["Keep-Alive: timeout=2"]),
    ),
    withDesc("not XML", http("200 OK", "hello")),
    withDesc("empty", http("200 OK", "")),
    withDesc("no root", http("200 OK", "<other><device/></other>")),
    withDesc("no device", http("200 OK", "<root><x>1</x></root>")),
    withDesc(
      "unclosed",
      http(
        "200 OK",
        `<root><device><serviceList><service><serviceType>${WANIP}</serviceType><controlURL>/c</controlURL><SCPDURL>/s</SCPDURL>`,
      ),
    ),
    withDesc(
      "CDATA and entities",
      http(
        "200 OK",
        `<root><device><serviceList><service><serviceType><![CDATA[${WANIP}]]></serviceType><controlURL>/c?a=1&amp;b=2</controlURL><SCPDURL>/s</SCPDURL></service></serviceList></device></root>`,
      ),
    ),
    withDesc(
      "attributes and comments",
      http(
        "200 OK",
        `<!-- c --><root a="1"><!-- d --><device id='x'><serviceList><service n="1"><serviceType>${WANIP}</serviceType><controlURL>/c</controlURL><SCPDURL>/s</SCPDURL></service></serviceList></device></root>`,
      ),
    ),
    withDesc(
      "white space in values",
      http(
        "200 OK",
        `<root>\n <device>\n  <serviceList>\n   <service>\n    <serviceType> ${WANIP} </serviceType>\n    <controlURL> /c </controlURL>\n    <SCPDURL>/s</SCPDURL>\n   </service>\n  </serviceList>\n </device>\n</root>`,
      ),
    ),
    withServices("not nested", [{ type: WANIP, control: "/c", scpd: "/s" }], false),
    withServices("WANIPConnection:2", [
      { type: "urn:schemas-upnp-org:service:WANIPConnection:2", control: "/c2", scpd: "/s" },
    ]),
    withServices("WANPPPConnection:1", [
      { type: "urn:schemas-upnp-org:service:WANPPPConnection:1", control: "/ppp", scpd: "/s" },
    ]),
    withServices("PPP before IP: the first listed", [
      { type: "urn:schemas-upnp-org:service:WANPPPConnection:1", control: "/ppp", scpd: "/s" },
      { type: WANIP, control: "/ip", scpd: "/s" },
    ]),
    withServices("another service only", [
      { type: "urn:schemas-upnp-org:service:WANCommonInterfaceConfig:1", control: "/c", scpd: "/s" },
    ]),
    withServices("no services", []),
    withServices("no control URL", [{ type: WANIP, scpd: "/s" }]),
    withServices("no SCPD URL", [{ type: WANIP, control: "/c" }]),
    withServices("empty control URL", [{ type: WANIP, control: "", scpd: "/s" }]),
    withServices("first without control URL, second with", [
      { type: WANIP, scpd: "/s" },
      { type: WANIP, control: "/c", scpd: "/s" },
    ]),
    withServices("a relative control URL", [{ type: WANIP, control: "ctl/IPConn", scpd: "s.xml" }]),
    withServices("an absolute control URL", [
      { type: WANIP, control: "http://127.0.0.1:%PRT%/abs/ctl?x=1", scpd: "/s" },
    ]),
    withServices("a control URL of 0", [{ type: WANIP, control: "0", scpd: "/s" }]),
    withServices("a numeric control URL", [{ type: WANIP, control: "123", scpd: "45" }]),
    ...[
      "0123",
      "1.50",
      "1e2",
      "0x1F",
      "-5",
      "+7",
      "00",
      "0.0",
      "true",
      "false",
      ".5",
      "1.",
      "-0",
      "12abc",
      "1e",
      "0x",
      "9007199254740993",
      "1_0",
      "-.5e1",
      "0e0",
    ].map((control) => withServices("control URL " + control, [{ type: WANIP, control, scpd: "/s" }])),
    withServices("SCPD URL false", [{ type: WANIP, control: "/c", scpd: "false" }]),
    withServices("SCPD URL 0.00", [{ type: WANIP, control: "/c", scpd: "0.00" }]),
    withServices("an https control URL", [{ type: WANIP, control: "https://127.0.0.1:%PRT%/c", scpd: "/s" }]),
    withSoap(
      "soap fault",
      http("500 Internal Server Error", soapAnswer("<s:Fault><faultcode>s:Client</faultcode></s:Fault>")),
    ),
    withSoap("soap 200 with a fault", http("200 OK", soapAnswer("<s:Fault><faultcode>s:Client</faultcode></s:Fault>"))),
    withSoap("soap with another prefix", http("200 OK", soapAnswer(ipAnswer, "SOAP-ENV"))),
    withSoap(
      "soap answer with another inner prefix",
      http("200 OK", soapAnswer(ipAnswer.replace(/u:/g, "m:").replace("xmlns:u", "xmlns:m"))),
    ),
    withSoap(
      "soap answer without a prefix",
      http(
        "200 OK",
        soapAnswer(
          "<GetExternalIPAddressResponse><NewExternalIPAddress>1.2.3.4</NewExternalIPAddress></GetExternalIPAddressResponse>",
        ),
      ),
    ),
    withSoap(
      "soap answer as an attribute's name",
      http("200 OK", `<s:Envelope><s:Body x:GetExternalIPAddressResponse="1">text</s:Body></s:Envelope>`),
    ),
    withSoap("soap empty body", http("200 OK", soapAnswer(""))),
    withSoap(
      "soap two bodies",
      http("200 OK", `<s:Envelope><s:Body>${ipAnswer}</s:Body><s:Body>${ipAnswer}</s:Body></s:Envelope>`),
    ),
    withSoap("soap no envelope", http("200 OK", `<s:Body>${ipAnswer}</s:Body>`)),
    withSoap("soap not XML", http("200 OK", "ok")),
    withSoap("soap empty", http("200 OK", "")),
    withSoap("soap chunked", chunked(soapAnswer(ipAnswer))),
    withSoap(
      "soap empty address",
      http(
        "200 OK",
        soapAnswer(
          `<u:GetExternalIPAddressResponse xmlns:u="${WANIP}"><NewExternalIPAddress></NewExternalIPAddress></u:GetExternalIPAddressResponse>`,
        ),
      ),
    ),
    withSoap("soap self-closed answer", http("200 OK", soapAnswer(`<u:GetExternalIPAddressResponse/>`))),
  ];
}

async function upnpCases(natApi: any) {
  const run = async (c: UpnpCase) => {
    const requests: string[] = [];
    const server = net.createServer((socket) => {
      let data = Buffer.alloc(0);
      socket.on("error", () => undefined);
      socket.on("data", (chunk) => {
        data = Buffer.concat([data, chunk]);
        for (;;) {
          const end = data.indexOf("\r\n\r\n");
          if (end < 0) {
            return;
          }
          const head = data.subarray(0, end + 4).toString("latin1");
          const length = Number(/content-length: (\d+)/i.exec(head)?.[1] ?? 0);
          if (data.length < end + 4 + length) {
            return;
          }
          requests.push(
            data
              .subarray(0, end + 4 + length)
              .toString("latin1")
              .replaceAll(String(port), "%PRT%"),
          );
          data = data.subarray(end + 4 + length);
          const reply = head.startsWith("GET") ? c.get : c.post;
          if (reply === undefined) {
            socket.destroy();
            return;
          }
          const text = reply.replaceAll("%PRT%", String(port));
          socket.write(Buffer.from(text, "utf8"));
          if (/connection: close/i.test(text) || head.startsWith("POST")) {
            socket.end();
          }
        }
      });
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    const port = (server.address() as net.AddressInfo).port;
    const before = sockets.length;
    const client = await natApi.createUpnpClient();
    const mine = sockets.slice(before);
    const promise = client.externalIp();
    const searches = mine.map((s) => ({ options: s.options, bound: s.bound, sent: s.sent.map((m) => ({ ...m })) }));
    for (const text of c.ssdp) {
      mine[0].emit("message", Buffer.from(text.replaceAll("%PRT%", String(port))), {
        address: "192.0.2.1",
        port: 1900,
      });
    }
    const outcome = await settle(promise, 3000);
    client.destroy();
    server.close();
    return { ...c, searches, requests, outcome };
  };
  // A few together: the ones that find nothing each take the search's 1.8 s. (Each case's sockets
  // are the ones made between its two awaits, so they are started one after another.)
  const done = [];
  const list = upnpCaseList();
  // (The first connections of a busy process can run into Node's connect attempt timeout: one
  // case is run before the rest, and a case that timed out connecting is run again.)
  await run(list[0]);
  for (let i = 0; i < list.length; i += 8) {
    const running = [];
    for (const c of list.slice(i, i + 8)) {
      const before = sockets.length;
      const one = run(c);
      while (sockets.length === before) {
        await new Promise((resolve) => setImmediate(resolve));
      }
      await new Promise((resolve) => setImmediate(resolve));
      await new Promise((resolve) => setImmediate(resolve));
      running.push(one);
    }
    for (const [k, result] of (await Promise.all(running)).entries()) {
      let r = result;
      for (let again = 0; again < 5 && r.outcome.includes("ETIMEDOUT"); again++) {
        r = await run(list[i + k]);
      }
      done.push(r);
    }
  }
  return done;
}

async function pmpCases(natApi: any) {
  const rand = random(31);
  const ok = "0080" + "0000" + "00001234" + "6d374f83";
  const list = [
    ok,
    ok + "ffff",
    "0080",
    "00800000",
    "0080000000001234",
    "0080000000001234aabbcc",
    "00",
    "",
    "0180" + ok.slice(4),
    "0081" + ok.slice(4),
    "0000" + ok.slice(4),
    "0080" + "0001" + ok.slice(8),
    "0080" + "0003" + ok.slice(8),
    "0080" + "0100" + ok.slice(8),
    "0280" + "0005" + ok.slice(8),
    "0082",
    "0180",
    "ff80",
  ];
  for (let i = 0; i < 80; i++) {
    const b = Buffer.from(ok, "hex");
    b[Math.floor(rand() * 4)] = Math.floor(rand() * 256);
    list.push(b.subarray(0, 2 + Math.floor(rand() * 11)).toString("hex"));
  }
  const out = [];
  let request: unknown;
  for (const hex of list) {
    const before = sockets.length;
    const client = await natApi.createPmpClient("192.0.2.1");
    const socket = sockets[before];
    const promise = client.externalIp();
    request = { options: socket.options, bound: socket.bound, sent: socket.sent };
    let threw = false;
    try {
      socket.emit("message", Buffer.from(hex, "hex"), { address: "192.0.2.1", port: 5351 });
    } catch {
      threw = true;
    }
    let outcome = await settle(promise, 20);
    if (outcome === "resolved") {
      outcome = "resolved " + ((await promise) as { ip: number[] }).ip.join(".");
    } else if (outcome.startsWith("rejected")) {
      outcome = "rejected";
    }
    out.push({ hex, threw, outcome });
    client.close();
  }
  return { request, answers: out };
}

async function gatewayCases() {
  const base = path.join(nodeModules, "network-default-gateway/dist/src/platforms");
  const load = async (file: string) => esmImport(pathToFileURL(path.join(base, file)).href);
  const { WindowsPlatform } = await load("windows/windows-platform.js");
  const { LinuxPlatform } = await load("linux/linux-platform.js");
  const { MacOSPlatform } = await load("macos/macos-platform.js");
  type Call = { cmds: string[]; input: string | null; output?: string; error?: boolean };
  const run = async (
    Platform: any,
    platform: string,
    answer: (cmds: string[], input: string | undefined, index: number) => string,
  ) => {
    const calls: Call[] = [];
    const spawner = async (cmds: string[], input?: string) => {
      const call: Call = { cmds: cmds.map(String), input: input ?? null };
      const index = calls.length;
      calls.push(call);
      try {
        call.output = answer(cmds, input, index);
        return call.output;
      } catch (err) {
        call.error = true;
        throw err;
      }
    };
    try {
      const result = await new Platform(spawner).defaultGateway("IPv4");
      return { platform, calls, has: result.gateway !== undefined, gateway: result.gateway ?? null };
    } catch (err) {
      return { platform, calls, error: true };
    }
  };
  const fail = (): string => {
    throw new Error("Error while parsing node command");
  };
  const out = [];

  const windows = (routes: unknown, addresses: unknown) =>
    run(WindowsPlatform, "win32", (_cmds, _input, index) => {
      const value = index === 0 ? routes : addresses;
      if (value === fail) {
        return fail();
      }
      return typeof value === "string" ? value : JSON.stringify(value);
    });
  const a = (ifIndex: unknown, ip: string, more: object = {}) => ({
    ifIndex,
    IPAddress: ip,
    InterfaceAlias: "Ethernet",
    AddressFamily: 2,
    PrefixLength: 24,
    AddressState: 4,
    ...more,
  });
  const r = (ifIndex: unknown, hop: unknown, metric: unknown) => ({ ifIndex, NextHop: hop, InterfaceMetric: metric });
  const wAddresses = [
    a(12, "192.168.0.10"),
    a(12, "fe80::1", { AddressFamily: 23 }),
    a(7, "10.8.0.2"),
    a(1, "127.0.0.1"),
  ];
  const windowsCases: [unknown, unknown][] = [
    [r(12, "192.168.0.1", 25), a(12, "192.168.0.10")],
    [[r(12, "192.168.0.1", 25)], wAddresses],
    [[r(12, "192.168.0.1", 25), r(7, "10.8.0.1", 5)], wAddresses],
    [[r(7, "10.8.0.1", 5), r(12, "192.168.0.1", 25)], wAddresses],
    [[r(7, "10.8.0.1", 25), r(12, "192.168.0.1", 25)], wAddresses],
    [[r(7, "10.8.0.1", "9"), r(12, "192.168.0.1", "10")], wAddresses],
    [[r(7, "10.8.0.1", 9), r(12, "192.168.0.1", "10")], wAddresses],
    [[r(7, "10.8.0.1", null), r(12, "192.168.0.1", 0)], wAddresses],
    [[r(7, "10.8.0.1", undefined), r(12, "192.168.0.1", 3)], wAddresses],
    [[r(7, "10.8.0.1", true), r(12, "192.168.0.1", 2)], wAddresses],
    [[r(7, "10.8.0.1", [3]), r(12, "192.168.0.1", 20)], wAddresses],
    [[r(7, "10.8.0.1", {}), r(12, "192.168.0.1", 20)], wAddresses],
    [[r(12, "192.168.0.1", 25)], [a(12, "fe80::1", { AddressFamily: 23 })]],
    [[r(12, "192.168.0.1", 25)], [a(12, "192.168.0.10", { AddressState: 1 })]],
    [[r(12, "192.168.0.1", 25)], [a(12, "192.168.0.10", { AddressFamily: "2" })]],
    [[r(12, "192.168.0.1", 25)], [a(13, "192.168.0.10")]],
    [[r(12, "192.168.0.1", 25)], [a("12", "192.168.0.10")]],
    [[r("12", "192.168.0.1", 25)], [a("12", "192.168.0.10")]],
    [[r(undefined, "192.168.0.1", 25)], [a(undefined, "192.168.0.10")]],
    [[r(null, "192.168.0.1", 25)], [a(null, "192.168.0.10")]],
    [[r([12], "192.168.0.1", 25)], [a([12], "192.168.0.10")]],
    [[r(12, undefined, 25)], [a(12, "192.168.0.10")]],
    [[r(12, null, 25)], [a(12, "192.168.0.10")]],
    [[r(12, 5, 25)], [a(12, "192.168.0.10")]],
    [[r(12, "", 25)], [a(12, "192.168.0.10")]],
    [[r(12, "192.168.0.1", 25)], [a(12, "192.168.0.10", { NextHop: "overridden" })]],
    [[null], wAddresses],
    [[r(12, "192.168.0.1", 25)], [null]],
    [[5, r(12, "192.168.0.1", 25)], wAddresses],
    [[r(12, "192.168.0.1", 25), r(1.5, "x", 1), r(true, "y", 1), r("a b", "z", 1), r({}, "w", 1)], wAddresses],
    [[], wAddresses],
    ["", wAddresses],
    ["not json", wAddresses],
    [[r(12, "192.168.0.1", 25)], ""],
    [[r(12, "192.168.0.1", 25)], "{"],
    [[r(12, "192.168.0.1", 25)], []],
    [fail, wAddresses],
    [[r(12, "192.168.0.1", 25)], fail],
    ["5", "6"],
    ['"text"', wAddresses],
  ];
  for (const [routes, addresses] of windowsCases) {
    out.push(await windows(routes, addresses));
  }

  const linux = (routes: unknown, addrs: Record<string, unknown>) =>
    run(LinuxPlatform, "linux", (cmds, _input, index) => {
      const value = index === 0 ? routes : addrs[cmds[4]];
      if (value === fail || value === undefined) {
        return fail();
      }
      return typeof value === "string" ? value : JSON.stringify(value);
    });
  const lr = (dev: unknown, gateway: unknown, metric?: unknown) => ({
    dst: "default",
    gateway,
    dev,
    protocol: "dhcp",
    metric,
    flags: [],
  });
  const la = (ifname: string, local: string, more: object = {}, info: object = {}) => ({
    ifindex: 2,
    ifname,
    flags: ["BROADCAST", "MULTICAST", "UP", "LOWER_UP"],
    mtu: 1500,
    operstate: "UP",
    addr_info: [
      { family: "inet", local, prefixlen: 24, broadcast: "192.168.0.255", scope: "global", ...info },
      { family: "inet6", local: "fe80::1", prefixlen: 64, scope: "link" },
    ],
    ...more,
  });
  const lAddrs = {
    eth0: [la("eth0", "192.168.0.10")],
    wlan0: [la("wlan0", "192.168.1.10")],
    tun0: [la("tun0", "10.8.0.2", { operstate: "UNKNOWN" })],
  };
  const linuxCases: [unknown, Record<string, unknown>][] = [
    [[lr("eth0", "192.168.0.1", 100)], lAddrs],
    [[lr("eth0", "192.168.0.1", 100), lr("wlan0", "192.168.1.1", 600)], lAddrs],
    [[lr("wlan0", "192.168.1.1", 600), lr("eth0", "192.168.0.1", 100)], lAddrs],
    [[lr("wlan0", "192.168.1.1"), lr("eth0", "192.168.0.1")], lAddrs],
    [[lr("wlan0", "192.168.1.1", 100), lr("eth0", "192.168.0.1", 100)], lAddrs],
    [[lr("tun0", "10.8.0.1", 50), lr("eth0", "192.168.0.1", 100)], lAddrs],
    [[lr("tun0", "10.8.0.1", 50)], lAddrs],
    [[lr("eth0", undefined, 100)], lAddrs],
    [[lr("eth0", "192.168.0.1", 100)], { eth0: [la("eth0", "192.168.0.10", {}, { gateway: "from the address" })] }],
    [[lr("eth0", "192.168.0.1", 100)], { eth0: [la("eth0", "192.168.0.10", {}, { metric: 5 })] }],
    [[lr("eth0", "192.168.0.1", 100)], { eth0: la("eth0", "192.168.0.10") }],
    [[lr("eth0", "192.168.0.1", 100)], { eth0: [la("eth1", "192.168.0.10")] }],
    [[lr("eth0", "192.168.0.1", 100)], { eth0: [la("eth0", "192.168.0.10", { addr_info: undefined })] }],
    [[lr("eth0", "192.168.0.1", 100)], { eth0: [la("eth0", "192.168.0.10", { addr_info: [] })] }],
    [
      [lr("eth0", "192.168.0.1", 100)],
      { eth0: [la("eth0", "192.168.0.10", { addr_info: [null, 5, { family: "inet" }] })] },
    ],
    [[lr("eth0", "192.168.0.1", 100)], { eth0: [la("eth0", "192.168.0.10", { operstate: "DOWN" })] }],
    [[lr("eth0", "192.168.0.1", 100)], { eth0: [null] }],
    [[lr("eth0", "192.168.0.1", 100)], { eth0: [] }],
    [[lr("eth0", "192.168.0.1", 100)], { eth0: "" }],
    [[lr("eth0", "192.168.0.1", 100)], { eth0: "garbage" }],
    [[lr("eth0", "192.168.0.1", 100)], {}],
    [[lr("eth0", "192.168.0.1", 100), lr("missing", "192.168.1.1", 1)], lAddrs],
    [[lr(undefined, "192.168.0.1", 100)], { undefined: [la("eth0", "192.168.0.10", { ifname: undefined })] }],
    [[lr(5, "192.168.0.1", 100)], { "5": [la("eth0", "192.168.0.10", { ifname: 5 })] }],
    [[null], lAddrs],
    [[7], { undefined: [la("x", "192.168.0.10", { ifname: undefined })] }],
    [[], lAddrs],
    ["", lAddrs],
    ["[", lAddrs],
    [{}, lAddrs],
    ["null", lAddrs],
    ['""', lAddrs],
    ['"abc"', lAddrs],
    ["5", lAddrs],
    [fail, lAddrs],
  ];
  for (const [routes, addrs] of linuxCases) {
    out.push(await linux(routes, addrs));
  }

  const grep = (key: string, input: string | undefined) => {
    const found = (input ?? "").split("\n").filter((l) => l.includes(key));
    if (found.length === 0) {
      fail();
    }
    return found.join("\n").trim();
  };
  const awk = (input: string | undefined) =>
    (input ?? "")
      .split("\n")
      .map((l) => l.trim().split(/[ \t]+/)[1] ?? "")
      .join("\n")
      .trim();
  const mac = (route: unknown, ifconfig: unknown) =>
    run(MacOSPlatform, "darwin", (cmds, input) => {
      if (cmds[0] === "route" || cmds[0] === "ifconfig") {
        const value = cmds[0] === "route" ? route : ifconfig;
        return value === fail ? fail() : String(value);
      }
      return cmds[0] === "grep" ? grep(cmds[1], input) : awk(input);
    });
  const route = (gateway = "    gateway: 192.168.0.1", iface = "  interface: en0") =>
    [
      "route to: default",
      "destination: default",
      "       mask: default",
      gateway,
      iface,
      "      flags: <UP,GATEWAY,DONE,STATIC,PRCLONING,GLOBAL>",
      " recvpipe  sendpipe  ssthresh  rtt,msec    rttvar  hopcount      mtu     expire",
      "       0         0         0         0         0         0      1500         0",
    ]
      .filter((l) => l !== "")
      .join("\n")
      .trim();
  const ifconfig = (
    inet = "\tinet 192.168.0.169 netmask 0xffffff00 broadcast 192.168.0.255",
    status = "\tstatus: active",
  ) =>
    [
      "en0: flags=8863<UP,BROADCAST,SMART,RUNNING,SIMPLEX,MULTICAST> mtu 1500",
      "\toptions=6460<TSO4,TSO6,CHANNEL_IO,PARTIAL_CSUM,ZEROINVERT_CSUM>",
      "\tether 1c:57:dc:00:00:01",
      "\tinet6 fe80::1c2b:1%en0 prefixlen 64 secured scopeid 0xe",
      inet,
      "\tnd6 options=201<PERFORMNUD,DAD>",
      "\tmedia: autoselect",
      status,
    ]
      .filter((l) => l !== "")
      .join("\n")
      .trim();
  const macCases: [unknown, unknown][] = [
    [route(), ifconfig()],
    [route("    gateway: 10.0.0.1"), ifconfig("\tinet 10.0.0.5 netmask 0xff000000 broadcast 10.255.255.255")],
    [route(), ifconfig(undefined, "\tstatus: inactive")],
    [route(), ifconfig(undefined, "")],
    [route(), ifconfig("")],
    [route(), ifconfig("\tinet 192.168.0.169")],
    [route(), ifconfig("\tinet 192.168.0.169 netmask")],
    [route(), ifconfig("\tinet 192.168.0.169 netmask 0xffffffffff")],
    [route(), ifconfig("\tinet 192.168.0.169 netmask 0xffffffffffffffffffffffffffffffff")],
    [route(), ifconfig("\tinet 192.168.0.169 netmask zz")],
    [route(), ifconfig("\tinet 192.168.0.169 netmask 255.255.255.0")],
    [route(), ifconfig("\tinet 192.168.0.169 netmask -0xff")],
    [route(), ifconfig("\tnetmask 0xffffff00 inet")],
    [route(), ifconfig("\tinet\u00a0192.168.0.169 netmask 0xffffff00\n\tinet 10.0.0.9 netmask 0xff000000")],
    [route(""), ifconfig()],
    [route("    gateway:"), ifconfig()],
    [route("    gateway: 192.168.0.1\n    gateway: 192.168.0.2"), ifconfig()],
    [route(undefined, ""), ifconfig()],
    [route(undefined, "  interface: en0\n  interface: en1"), ifconfig()],
    ["", ifconfig()],
    [fail, ifconfig()],
    [route(), fail],
  ];
  for (const [routeText, ifconfigText] of macCases) {
    out.push(await mac(routeText, ifconfigText));
  }
  return out;
}

const sockets: FakeSocket[] = [];

async function main() {
  // (The NAT-PMP client keeps a second promise of each request that nobody handles.)
  process.on("unhandledRejection", () => undefined);
  const traceroute = tracerouteCases();
  const report = reportCases();
  const stun = stunCases();
  const gateway = await gatewayCases();

  // The packages' sockets and this PC's network cards, replaced before the package loads.
  (dgram as any).createSocket = (options: unknown) => {
    const socket = new FakeSocket(options);
    sockets.push(socket);
    return socket;
  };
  (os as any).networkInterfaces = () => ({
    lo: [
      {
        address: "127.0.0.1",
        netmask: "255.0.0.0",
        family: "IPv4",
        mac: "00:00:00:00:00:00",
        internal: true,
        cidr: "127.0.0.1/8",
      },
    ],
    eth0: [
      {
        address: "192.0.2.10",
        netmask: "255.255.255.0",
        family: "IPv4",
        mac: "02:00:00:00:00:01",
        internal: false,
        cidr: "192.0.2.10/24",
      },
    ],
  });
  const log = console.log;
  const printed: string[] = [];
  console.log = (...args: unknown[]) => printed.push(args.join(" "));
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const natApi = require("@xmcl/nat-api");
  const pmp = await pmpCases(natApi);
  const upnp = await upnpCases(natApi);
  console.log = log;
  process.stdout.write(
    JSON.stringify({ traceroute, report, stun, gateway, pmp, upnp, printed: printed.length }, null, 1),
    () => process.exit(0),
  );
}

void main();
