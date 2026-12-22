import { fixtureApi, fixtureState } from "./fixture";
import { MusicPage } from "./music_page";

export default {
  title: "pages/Cosmetics/Music",
};

export const Stages = () => {
  (window as any).launcher = { ...(window as any).launcher, music: fixtureApi(fixtureState()) };
  return (
    <div style={{ height: 711 }}>
      <MusicPage />
    </div>
  );
};
