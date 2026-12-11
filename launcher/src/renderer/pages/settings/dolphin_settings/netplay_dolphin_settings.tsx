import { DolphinLaunchType } from "@dolphin/types";

import { DolphinGroup } from "./dolphin_settings";

export const NetplayDolphinGroup = () => {
  return <DolphinGroup dolphinType={DolphinLaunchType.NETPLAY} />;
};
