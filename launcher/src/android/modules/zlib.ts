// zlib for the Android bundle: the synchronous deflate/inflate the replay and spectate code use, by pako.
import { Buffer } from "buffer";
import pako from "pako";

export function inflateSync(data: Uint8Array, _options?: { maxOutputLength?: number }): Buffer {
  return Buffer.from(pako.inflate(data));
}
export function deflateSync(data: Uint8Array | string, options?: { level?: number }): Buffer {
  return Buffer.from(pako.deflate(data, { level: (options?.level ?? 6) as any }));
}
export function inflateRawSync(data: Uint8Array): Buffer {
  return Buffer.from(pako.inflateRaw(data));
}
export function deflateRawSync(data: Uint8Array | string, options?: { level?: number }): Buffer {
  return Buffer.from(pako.deflateRaw(data, { level: (options?.level ?? 6) as any }));
}
export function gunzipSync(data: Uint8Array): Buffer {
  return Buffer.from(pako.ungzip(data));
}
export function gzipSync(data: Uint8Array | string): Buffer {
  return Buffer.from(pako.gzip(data));
}
export default { inflateSync, deflateSync, inflateRawSync, deflateRawSync, gunzipSync, gzipSync };
