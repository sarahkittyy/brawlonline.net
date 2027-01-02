import { useWaitingRoom } from "@/lib/hooks/use_settings";

import { WaitingRoomSettingView } from "./waiting_room_setting_view";

/** "Waiting Room": a running game takes a change from its next waiting room, so it is never off. */
export const WaitingRoomSetting = () => {
  const [waitingRoom, setWaitingRoom] = useWaitingRoom();
  return <WaitingRoomSettingView value={waitingRoom} onChange={(value) => void setWaitingRoom(value)} />;
};
