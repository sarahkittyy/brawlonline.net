/**
 * The online input delay setting (`inputDelay`, Dolphin.ini `[Online] InputDelay`): the frames
 * between a player's button press and the game using it, for that player's own inputs, as Slippi's
 * delay frames.
 *
 * A profile (0 Normal, the default; -1 Aggressive; -2 Smooth) has Dolphin pick the frames from the
 * ping at the start of each game (`Gprb::Session::ProfileInputDelay`), and in an Other Games room
 * each time someone joins (`Machine::PickInputDelay`). Each player plays their own profile: a
 * player's delay smooths their own screen only.
 * A number of frames (0-8, the setting's Automatic switch off) is played as it is, in every mode:
 * a player's delay costs only their own screen (until 2026-10-23 Direct and rooms only). 1-8 are
 * stored as they are; 0 frames as -3 (`INPUT_DELAY_ZERO_FRAMES`), 0 being Normal.
 * Match Offline is stored as -4 (`INPUT_DELAY_MATCH_OFFLINE`), which only the launcher knows: the game gets its
 * frames (`inputDelayForGame`).
 */
export const INPUT_DELAY_NORMAL = 0;
export const INPUT_DELAY_AGGRESSIVE = -1;
export const INPUT_DELAY_SMOOTH = -2;
export const INPUT_DELAY_ZERO_FRAMES = -3;
export const INPUT_DELAY_MATCH_OFFLINE = -4;
/** Fixed half-frame delays (1.5..8.5) are stored as `INPUT_DELAY_HALF_OFFSET + Math.floor(frames)` (11..18). */
export const INPUT_DELAY_HALF_OFFSET = 10;
export const INPUT_DELAY_MAX_SETTING = INPUT_DELAY_HALF_OFFSET + 8;

/**
 * "Match Offline" (docs/design/every-game.md §4; Sarah's board, 2026-12-06): a fixed delay that makes an online game
 * feel like offline, as Settings > Game's button and the first start's question set it. 2 frames: what the players
 * who fix their delay pick most (96 of 268 Fixed players with 10+ games, 2026-11-20; GitHub #72's 2-3 frames for
 * console parity). "Lowest Recommended Delay" is Automatic, Normal (the default).
 *
 * Stored as its own setting (`INPUT_DELAY_MATCH_OFFLINE`), not as 2 frames, because the frames depend on the
 * picture: EmissaryRecomp's Interpolate (above 60 FPS, Config.toml `[video] frame_interpolation_mode =
 * "interpolate"`) shows each frame a frame late, so Match Offline plays a frame less there (`matchOfflineFrames`).
 * Before 2026-12-10 the button stored 2 frames; SettingsManager makes a stored 2 Match Offline once.
 */
export const MATCH_OFFLINE_FRAMES = 2;

/**
 * A setting stored before Match Offline was its own (2026-12-10): 2 frames, which its button stored and Settings showed
 * as Match Offline, becomes Match Offline; anything else stays. SettingsManager does it once.
 */
export function splitMatchOffline(stored: unknown): unknown {
  return stored === MATCH_OFFLINE_FRAMES ? INPUT_DELAY_MATCH_OFFLINE : stored;
}

/** The frames of input delay EmissaryRecomp's Interpolate adds: it shows a frame once the next one is made. */
export const INTERPOLATE_DELAY_FRAMES = 1;

/** The frames Match Offline plays: `MATCH_OFFLINE_FRAMES`, less the frame Interpolate already adds. */
export function matchOfflineFrames(interpolates: boolean): number {
  return Math.max(0, MATCH_OFFLINE_FRAMES - (interpolates ? INTERPOLATE_DELAY_FRAMES : 0));
}

/**
 * The setting as the game takes it (Dolphin.ini `[Online] InputDelay`, input-delay.json): Match Offline as its frames
 * for the picture the game is played with (`interpolates`: EmissaryRecomp interpolating), anything else as it is.
 */
export function inputDelayForGame(setting: number, interpolates: boolean): number {
  const normalized = normalizeInputDelay(setting);
  return normalized === INPUT_DELAY_MATCH_OFFLINE ? inputDelayFromFrames(matchOfflineFrames(interpolates)) : normalized;
}

/** The profiles, as the setting lists them: least delay first. */
export const INPUT_DELAY_PROFILES: readonly number[] = [INPUT_DELAY_AGGRESSIVE, INPUT_DELAY_NORMAL, INPUT_DELAY_SMOOTH];

/** The numbers of frames a player can pick, as frames (not as stored). Dolphin takes 0-9 and 1.5-8.5 (11-18). */
export const INPUT_DELAY_FRAMES: readonly number[] = [0, 1, 1.5, 2, 2.5, 3, 4, 5, 6, 7, 8];

/** Whether a raw setting value is accepted by Dolphin (`Dolphin.ini` / `input-delay.json`). */
export function isValidGameInputDelay(setting: number): boolean {
  return (
    Number.isInteger(setting) &&
    ((setting >= INPUT_DELAY_ZERO_FRAMES && setting <= 9) ||
      (setting >= INPUT_DELAY_HALF_OFFSET + 1 && setting <= INPUT_DELAY_MAX_SETTING))
  );
}

/** Whether a setting is a profile (Automatic) rather than a number of frames. */
export function isInputDelayProfile(inputDelay: number): boolean {
  return INPUT_DELAY_PROFILES.includes(inputDelay);
}

/** A setting of a number of frames as those frames (-3 is 0; 11..18 are 1.5..8.5; Match Offline 2); a profile as null. */
export function inputDelayFrames(inputDelay: number): number | null {
  if (inputDelay === INPUT_DELAY_ZERO_FRAMES) {
    return 0;
  }
  if (inputDelay === INPUT_DELAY_MATCH_OFFLINE) {
    return MATCH_OFFLINE_FRAMES;
  }
  if (Number.isInteger(inputDelay) && inputDelay > 0 && inputDelay <= 9) {
    return inputDelay;
  }
  if (
    Number.isInteger(inputDelay) &&
    inputDelay >= INPUT_DELAY_HALF_OFFSET + 1 &&
    inputDelay <= INPUT_DELAY_MAX_SETTING
  ) {
    return inputDelay - INPUT_DELAY_HALF_OFFSET + 0.5;
  }
  return null;
}

/** A number of frames as the setting stores it (0 as -3; half-frames >= 1.5 as 10 + floor(frames)). */
export function inputDelayFromFrames(frames: number): number {
  if (frames === 0) {
    return INPUT_DELAY_ZERO_FRAMES;
  }
  if (!Number.isInteger(frames) && frames >= 1.5 && Math.round(frames * 2) === frames * 2) {
    return INPUT_DELAY_HALF_OFFSET + Math.floor(frames);
  }
  return frames;
}

/** A stored or ini value as the launcher uses it: a profile, one of the frames or Match Offline, else Normal. */
export function normalizeInputDelay(value: unknown): number {
  const n = typeof value === "string" ? Number(value.trim() === "" ? NaN : value) : value;
  return typeof n === "number" &&
    (INPUT_DELAY_PROFILES.includes(n) ||
      n === INPUT_DELAY_MATCH_OFFLINE ||
      INPUT_DELAY_FRAMES.includes(inputDelayFrames(n) ?? NaN))
    ? n
    : INPUT_DELAY_NORMAL;
}

/**
 * The offline input delay (Settings > Game > Input Delay's "Offline" switch, `offlineInputDelay`, on by default):
 * offline play (the menus, Training, Subspace, Versus, Project Punch, Other Games' Play offline) gets a delay on this
 * PC's controllers so practice feels like the player's online games (card 1295). Dolphin adds the
 * frames `offlineDelayFrames` gives (Dolphin.ini `[Online] OfflineInputDelay`, input-delay.json `offlineDelay`) and
 * none while anything online runs.
 *
 * Offline play already feels like an online game at 1 frame: offline, Brawl's pad thread reads the controller a field
 * before the frame uses it (17.5 ms), as the loop top's read at 1 frame does online (17.6-17.9 ms with the host
 * decode; docs/input-latency.md). So offline adds a frame less than the online delay it matches. Measured for P+ in
 * our Dolphin; Other Games' sessions not.
 */
export const OFFLINE_FEELS_LIKE_FRAMES = 1;

/**
 * The frames an Automatic profile plays at a low ping (under 90 ms, 74% of Normal's 1v1 games): Aggressive and Normal
 * 1, Smooth 2. What offline matches for a player on Automatic who has played no online game yet.
 */
export function profileUsualFrames(profile: number): number {
  return profile === INPUT_DELAY_SMOOTH ? 2 : 1;
}

/**
 * The online delay offline play matches, in frames: a Fixed setting's own (Match Offline's for the picture,
 * `interpolates`); on Automatic, the delay of the player's last online game (`lastOnline`, from game-status.json),
 * else the profile's usual. Interpolate's frame needs no making up: offline shows it too.
 */
export function onlineFramesToMatch(inputDelay: number, lastOnline: number | null, interpolates = false): number {
  const fixed = inputDelayFrames(inputDelayForGame(inputDelay, interpolates));
  if (fixed !== null) {
    return fixed;
  }
  if (lastOnline !== null && Number.isInteger(lastOnline) && lastOnline >= 0 && lastOnline <= 9) {
    return lastOnline;
  }
  return profileUsualFrames(normalizeInputDelay(inputDelay));
}

/** The frames Dolphin adds offline: none with the switch off, else what makes offline feel like `onlineFramesToMatch`. */
export function offlineDelayFrames(
  inputDelay: number,
  offlineOn: boolean,
  lastOnline: number | null,
  interpolates = false,
): number {
  return offlineOn
    ? Math.max(0, Math.floor(onlineFramesToMatch(inputDelay, lastOnline, interpolates) - OFFLINE_FEELS_LIKE_FRAMES))
    : 0;
}
