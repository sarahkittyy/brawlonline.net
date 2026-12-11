import { normalizeInputDelay, onlineFramesToMatch } from "@common/input_delay";

import { useInputDelay, useLastOnlineInputDelay, useOfflineInputDelay } from "@/lib/hooks/use_settings";

import { InputDelaySettingView } from "./input_delay_setting_view";

/**
 * "Input Delay" (input_delay_setting_view.tsx): the two ways to play, Automatic's profiles (Aggressive, Normal,
 * Smooth; picked from the ping at each game's start) or Fixed's 0-8 frames, and "Same delay offline". The delay
 * applies in every mode and right away, mid-game included (input-delay.json), when the slider is let go.
 * Match Offline shows 2 frames even where an EmissaryRecomp that interpolates gets 1 (its Interpolate adds the other).
 */
export const InputDelaySetting = () => {
  const [inputDelay, setInputDelay] = useInputDelay();
  const [offline, setOffline] = useOfflineInputDelay();
  const [lastOnline] = useLastOnlineInputDelay();
  const value = normalizeInputDelay(inputDelay);
  return (
    <InputDelaySettingView
      value={value}
      offline={offline ?? true}
      offlineFrames={onlineFramesToMatch(value, lastOnline ?? null)}
      onChange={(setting) => void setInputDelay(setting)}
      onOfflineChange={(on) => void setOffline(on)}
    />
  );
};
