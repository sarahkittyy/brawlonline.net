import { useEffect } from "react";
import { MemoryRouter } from "react-router-dom";

import { fixtureApi, fixtureProfile } from "../skins/profiles/fixture";
import { useProfiles } from "../skins/profiles/profiles_store";
import { WiiPage } from "./wii_page";
import { useWii } from "./wii_store";

export default {
  title: "pages/Wii page",
  component: WiiPage,
};

export const Page = () => {
  useProfiles.setState({ state: null });
  (window as any).launcher = {
    ...(window as any).launcher,
    wiiCard: {
      about: async () => ({ code: "WEND#1" }),
      drives: async () => [
        { folder: "E:/", name: "SDHC (E:)", bytes: 31.9e9, wrongFormat: null },
        { folder: "G:/", name: "BACKUP (G:)", bytes: 128e9, wrongFormat: "exFAT" },
      ],
      onProgress: () => () => undefined,
    },
    profiles: fixtureApi({
      current: "a",
      profiles: [
        fixtureProfile("a", "Profile 1", { skins: ["1", "2"], stages: ["x", "y"], songs: ["1", "2"] }),
        fixtureProfile("b", "Tournament", { skins: ["1", "2", "3"] }),
      ],
    }),
  };
  return (
    <MemoryRouter>
      <WiiPage />
    </MemoryRouter>
  );
};

/** Make SD card pressed. */
export const Cards = () => {
  useEffect(() => document.querySelector<HTMLElement>('[data-testid="wii-make"]')?.click(), []);
  return <Page />;
};

const made = { folder: "E:/", skins: 4, leftOut: [], signedIn: true, lite: false, onCard: true, online: true };

export const Made = () => {
  useEffect(() => useWii.setState({ made }), []);
  return <Page />;
};

export const MadeInAFolder = () => {
  useEffect(() => useWii.setState({ made: { ...made, folder: "C:/Wii/Project+ Wii SD", onCard: false } }), []);
  return <Page />;
};
