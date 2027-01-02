import type { WaitingRoomSettings } from "@settings/types";
import { WAITING_ROOM_RANDOM, WAITING_ROOM_SAME } from "@settings/types";
import React from "react";

import { SettingGroup } from "../settings_kit";
import { WaitingRoomSettingView } from "./waiting_room_setting_view";

export default {
  title: "pages/Settings/WaitingRoomSetting",
};

const Row = ({ initial }: { initial: WaitingRoomSettings }) => {
  const [value, setValue] = React.useState(initial);
  return <WaitingRoomSettingView value={value} onChange={setValue} />;
};

/** The Sandbag, a random CPU, the player's own character, and a chosen one. */
export const All = () => (
  <SettingGroup title="Game">
    <Row initial={{ cpu: false, level: 5, character: WAITING_ROOM_RANDOM }} />
    <Row initial={{ cpu: true, level: 5, character: WAITING_ROOM_RANDOM }} />
    <Row initial={{ cpu: true, level: 0, character: WAITING_ROOM_SAME }} />
    <Row initial={{ cpu: true, level: 9, character: 7 }} />
  </SettingGroup>
);
