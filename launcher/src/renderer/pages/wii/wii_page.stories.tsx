import { MemoryRouter } from "react-router-dom";

import { fixtureApi, fixtureProfile } from "../skins/profiles/fixture";
import { useProfiles } from "../skins/profiles/profiles_store";
import { WiiPage } from "./wii_page";

export default {
  title: "pages/Wii page",
  component: WiiPage,
};

export const Page = () => {
  useProfiles.setState({ state: null });
  (window as any).launcher = {
    ...(window as any).launcher,
    wiiCard: { about: async () => ({ code: "WEND#1" }), onProgress: () => () => undefined },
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
