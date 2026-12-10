import { normalizeInputDelay, onlineFramesToMatch } from "@common/input_delay";
import { useEffect } from "react";

import { useEmissary, watchEmissary } from "@/lib/emissary/use_emissary";
import {
  useInputDelay,
  useLastOnlineInputDelay,
  useOfflineInputDelay,
  usePlayProjectPlusWith,
} from "@/lib/hooks/use_settings";

import { InputDelaySettingView } from "./input_delay_setting_view";

/**
 * "Input Delay" (input_delay_setting_view.tsx): the two ways to play, Automatic's profiles (Aggressive, Normal,
 * Smooth; picked from the ping at each game's start) or Fixed's 0-8 frames, and "Same delay offline". The delay
 * applies in every mode and right away, mid-game included (input-delay.json), when the slider is let go.
 * Match Offline's frames are those of the game Play opens: a frame less in an EmissaryRecomp that interpolates.
 */
export const InputDelaySetting = () => {
  const [inputDelay, setInputDelay] = useInputDelay();
  const [offline, setOffline] = useOfflineInputDelay();
  const [lastOnline] = useLastOnlineInputDelay();
  const [playWith] = usePlayProjectPlusWith();
  const emissaryInterpolates = useEmissary((s) => s.state?.interpolates === true);
  useEffect(() => watchEmissary(), []);
  const interpolates = playWith === "emissary" && emissaryInterpolates;
  const value = normalizeInputDelay(inputDelay);
  return (
    <InputDelaySettingView
      value={value}
      interpolates={interpolates}
      offline={offline ?? true}
      offlineFrames={onlineFramesToMatch(value, lastOnline ?? null, interpolates)}
      onChange={(setting) => void setInputDelay(setting)}
      onOfflineChange={(on) => void setOffline(on)}
    />
  );
};
