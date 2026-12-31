import type { HdTexturesState, SkinsApi, TexturePack } from "@skins/types";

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
const progress = { state: "idle" as const, current: 0, total: 0 };
let hd: HdTexturesState[] = [
  { build: "pplus", game: "Project+", installed: true, enabled: true, size: 602_603_376, progress },
  { build: "cobalt-x", game: "Cobalt X", installed: false, enabled: false, size: 1_615_839_596, progress },
];
const change = (build: string, to: Partial<HdTexturesState>) => {
  hd = hd.map((h) => (h.build === build ? { ...h, ...to } : h));
};

const stub: Partial<SkinsApi> = {
  async hdTextures() {
    return hd;
  },
  async setHdTextures(build, on) {
    change(build, { enabled: on });
  },
  async removeHdTextures(build) {
    change(build, { installed: false });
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
  onHdTexturesProgress: () => () => undefined,
};

(window as any).launcher = { ...(window as any).launcher, skins: stub };

export default {
  title: "pages/Skins/TexturePacks",
  component: TexturePacks,
};

export const Packs = () => (
  <div style={{ width: 860, padding: 16 }}>
    <TexturePacks builds={[{ id: "cobalt-x", name: "Cobalt X" }]} added={0} />
  </div>
);
