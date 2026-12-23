import type { SkinsApi, TexturePack } from "@skins/types";

import { TexturePacks } from "./texture_packs";

let packs: TexturePack[] = [
  { folder: "RSBE01", build: "", name: "RSBE01", size: 48_000_000, files: 210, enabled: false, own: false, path: "" },
  {
    folder: "RSBE01-cobalt-x",
    build: "cobalt-x",
    name: "Clean HUD",
    size: 6_200_000,
    files: 64,
    enabled: true,
    own: true,
    path: "",
  },
];
let hd = { installed: true, enabled: true, size: 602_603_376 };

const stub: Partial<SkinsApi> = {
  async hdTexturesState() {
    return { ...hd, progress: { state: "idle", current: 0, total: 0 } };
  },
  async setHdTextures(on) {
    hd = { ...hd, enabled: on };
  },
  async removeHdTextures() {
    hd = { ...hd, installed: false };
  },
  async texturePacks() {
    return packs;
  },
  async setTexturePack(pack, on) {
    packs = packs.map((p) => (p.name === pack.name ? { ...p, enabled: on } : p));
  },
  async removeTexturePack(pack) {
    packs = packs.filter((p) => p.name !== pack.name);
  },
  async builds() {
    return [{ id: "cobalt-x", name: "Cobalt X" }];
  },
  onHdTexturesProgress: () => () => undefined,
};

(window as any).launcher = { ...(window as any).launcher, skins: stub };

export default {
  title: "pages/Skins/TexturePacks",
  component: TexturePacks,
};

export const Packs = () => (
  <div style={{ width: 860, padding: 16 }}>
    <TexturePacks onSkins={() => undefined} />
  </div>
);
