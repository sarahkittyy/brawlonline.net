import { format } from "date-fns";
import { describe, expect, it } from "vitest";

import { driverEventLines, driverEventsQuery, kernelGpuEventLines } from "./gpu_driver_events";

// As `wevtutil qe System /f:RenderedXml /rd:true` prints them: newest first, on one line.
const NVLDDMKM_153 =
  "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='nvlddmkm'/>" +
  "<EventID Qualifiers='0'>153</EventID><Version>0</Version><Level>2</Level><Task>0</Task><Opcode>0</Opcode>" +
  "<TimeCreated SystemTime='2026-11-26T13:25:11.8396241Z'/><Channel>System</Channel><Computer>pc</Computer>" +
  "</System><EventData><Data>\\Device\\00000430</Data><Data>Error occurred on GPUID: 100</Data>" +
  "<Binary>0000</Binary></EventData><RenderingInfo Culture='en-US'><Level>Error</Level><Opcode>Info</Opcode>" +
  "</RenderingInfo></Event>";
const DISPLAY_4101 =
  "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Display'/>" +
  "<EventID Qualifiers='0'>4101</EventID><Level>3</Level><TimeCreated SystemTime='2026-11-26T13:24:39.6223384Z'/>" +
  "</System><EventData><Data>nvlddmkm</Data><Data></Data></EventData><RenderingInfo Culture='en-US'>" +
  "<Message>Display driver nvlddmkm stopped responding and has successfully recovered.</Message>" +
  "<Level>Warning</Level></RenderingInfo></Event>";
const NVLDDMKM_13 =
  "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='nvlddmkm'/>" +
  "<EventID Qualifiers='49322'>13</EventID><Level>2</Level><TimeCreated SystemTime='2026-11-26T12:31:19.8446503Z'/>" +
  "</System><EventData><Data>\\Device\\00000430</Data><Data>Graphics Exception: ESR 0x407020=0x101480 &amp; 0x0</Data>" +
  "</EventData><RenderingInfo Culture='en-US'><Level>Error</Level></RenderingInfo></Event>";

const local = (iso: string) => format(new Date(iso), "yyyy-MM-dd HH:mm:ss");

describe("driverEventLines", () => {
  it("writes one line per event, oldest first, with the message or else the data", () => {
    expect(driverEventLines(`${NVLDDMKM_153}${DISPLAY_4101}\r\n${NVLDDMKM_13}\r\n`)).toEqual([
      `${local(
        "2026-11-26T12:31:19.8446503Z",
      )} nvlddmkm 13 Error: \\Device\\00000430 | Graphics Exception: ESR 0x407020=0x101480 & 0x0`,
      `${local(
        "2026-11-26T13:24:39.6223384Z",
      )} Display 4101 Warning: Display driver nvlddmkm stopped responding and has successfully recovered.`,
      `${local("2026-11-26T13:25:11.8396241Z")} nvlddmkm 153 Error: \\Device\\00000430 | Error occurred on GPUID: 100`,
    ]);
  });

  it("is empty when there are none", () => {
    expect(driverEventLines("")).toEqual([]);
  });
});

describe("kernelGpuEventLines", () => {
  // As `journalctl _TRANSPORT=kernel -o short-iso --no-hostname` prints them, an amdgpu hang among other lines.
  const JOURNAL = [
    "2026-11-30T21:39:50+0200 kernel: amdgpu 0000:04:00.0: amdgpu: SMU is initialized successfully!",
    "2026-11-30T21:39:51+0200 kernel: usb 1-1.4: new full-speed USB device number 5 using xhci_hcd",
    "2026-11-30T21:40:01+0200 kernel: [drm] PSR support 0, DC PSR ver -1, sink PSR ver 0 DPCD caps 0x0 su_y_granularity 0",
    "2026-11-30T21:40:03+0200 kernel: amdgpu 0000:04:00.0: [drm] display mode changed",
    "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: ring gfx_0.0.0 timeout, signaled seq=1, emitted seq=3",
    "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: Process information: process dolphin pid 4321 thread dolphin:cs0 pid 4330",
    "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: GPU reset begin!",
    "2026-11-30T21:40:31+0200 kernel: [drm] VRAM is lost due to GPU reset!",
    "2026-11-30T21:40:31+0200 kernel: amdgpu 0000:04:00.0: amdgpu: GPU reset(2) succeeded!",
    "",
  ].join("\n");

  it("keeps the graphics driver's hang, reset and fault lines, oldest first", () => {
    expect(kernelGpuEventLines(JOURNAL)).toEqual([
      "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: ring gfx_0.0.0 timeout, signaled seq=1, emitted seq=3",
      "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: Process information: process dolphin pid 4321 thread dolphin:cs0 pid 4330",
      "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: GPU reset begin!",
      "2026-11-30T21:40:31+0200 kernel: [drm] VRAM is lost due to GPU reset!",
      "2026-11-30T21:40:31+0200 kernel: amdgpu 0000:04:00.0: amdgpu: GPU reset(2) succeeded!",
    ]);
  });

  it("keeps a page fault's process, address and status lines (kernel 6.18, bug report #463)", () => {
    const fault = [
      "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: [gfxhub] page fault (src_id:0 ring:24 vmid:3 pasid:558)",
      "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu:  Process project-plus-do pid 4321 thread project-p:cs0 pid 4330",
      "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu:   in page starting at address 0x0000800102345000 from client 0x1b (UTCL2)",
      "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: GCVM_L2_PROTECTION_FAULT_STATUS:0x00301430",
      "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t Faulty UTCL2 client ID: SQC (data) (0xa)",
      "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t MORE_FAULTS: 0x0",
      "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t WALKER_ERROR: 0x0",
      "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t PERMISSION_FAULTS: 0x3",
      "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t MAPPING_ERROR: 0x0",
      "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t RW: 0x0",
    ];
    const journal = [
      "2026-12-04T00:39:50+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: SMU is initialized successfully!",
      ...fault,
    ].join("\n");
    expect(kernelGpuEventLines(journal)).toEqual(fault);
  });

  it("keeps the newest 200", () => {
    const many = Array.from({ length: 250 }, (_, i) => `t${i} kernel: amdgpu: GPU reset begin!`).join("\n");
    const lines = kernelGpuEventLines(many);
    expect(lines).toHaveLength(200);
    expect(lines[0]).toBe("t50 kernel: amdgpu: GPU reset begin!");
  });
});

describe("driverEventsQuery", () => {
  it("asks for the display drivers' sources in the last 14 days", () => {
    const query = driverEventsQuery();
    expect(query).toContain("@Name='nvlddmkm' or ");
    expect(query).toContain("@Name='Display'");
    expect(query).toContain("timediff(@SystemTime) <= 1209600000");
  });
});
