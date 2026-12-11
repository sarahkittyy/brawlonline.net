import { DolphinLaunchType } from "@dolphin/types";

import { DolphinGroup } from "./dolphin_settings";

export const PlaybackDolphinGroup = () => {
  return <DolphinGroup dolphinType={DolphinLaunchType.PLAYBACK} />;
};
