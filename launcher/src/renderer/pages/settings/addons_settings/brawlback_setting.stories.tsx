import type { BrawlbackState } from "@dolphin/brawlback/types";

import { PlayProjectPlusWithView } from "../game_settings/play_project_plus_with_view";
import { BrawlbackSettingView } from "./brawlback_setting_view";

export default {
  title: "pages/Settings/Brawlback",
  // The states are fixtures (other mockups read them), not a story.
  excludeStories: ["states"],
};

const noop = () => undefined;

const MB = 1_000_000;
const latest = { version: "v1.0.0", downloadBytes: 96 * MB };
const installed = { version: "v1.0.0", bytes: 247 * MB };
const account = { id: "user_01", username: "sarah", displayName: "Sarah", avatarUrl: null };

const base: BrawlbackState = {
  status: "signedOut",
  folder: "C:\\Users\\you\\AppData\\Roaming\\Brawl Online\\netplay\\brawlback",
  account: null,
  dolphin: { installed: null, latest },
  cardReady: false,
  cardBytes: 1_900 * MB,
  disc: { status: "unknown", md5: null },
  job: null,
  enabled: true,
  connection: "off",
  online: null,
  queue: "idle",
  match: null,
  rooms: null,
  room: null,
  error: null,
};

// Signed in, the set-up at each of its steps.
const atDolphin: BrawlbackState = { ...base, status: "needsDolphin", account };
const atCard: BrawlbackState = { ...atDolphin, status: "needsCard", dolphin: { installed, latest } };
const atDisc: BrawlbackState = { ...atCard, status: "needsDisc", cardReady: true, cardBytes: 0 };
const done: BrawlbackState = {
  ...atDisc,
  status: "ready",
  disc: { status: "listed", md5: "d18726e6dfdc8bdbdad540b561051087" },
  connection: "online",
  online: 37,
};

export const states: Record<string, BrawlbackState> = {
  unsupported: { ...base, status: "unsupported", dolphin: { installed: null, latest: null } },
  signedOut: base,
  // Disconnect keeps what was downloaded: Remove shows now.
  signedOutAfterDisconnect: { ...base, dolphin: { installed, latest }, cardReady: true, cardBytes: 0 },
  signedOutError: { ...base, error: "Brawlback's sign-in did not answer (HTTP 503)." },
  signingIn: { ...base, status: "signingIn" },
  dolphinDownloading: { ...atDolphin, job: { kind: "dolphin", phase: "download", current: 41 * MB, total: 96 * MB } },
  dolphinUnpacking: { ...atDolphin, job: { kind: "dolphin", phase: "unpack", current: 0, total: 0 } },
  // A newer Brawlback release installing itself over the one here.
  updating: { ...atDolphin, job: { kind: "update", phase: "download", current: 9 * MB, total: 25 * MB } },
  dolphinError: { ...atDolphin, error: "Could not download Brawlback: HTTP 503" },
  // Cancel was clicked: nothing runs and nothing failed.
  dolphinCancelled: atDolphin,
  cardDownloading: { ...atCard, job: { kind: "card", phase: "download", current: 730 * MB, total: 1_900 * MB } },
  cardCopying: { ...atCard, job: { kind: "card", phase: "copy", current: 1_240 * MB, total: 1_900 * MB } },
  cardVerifying: { ...atCard, job: { kind: "card", phase: "verify", current: 610 * MB, total: 1_900 * MB } },
  cardError: {
    ...atCard,
    error: "Not enough space on drive C: for Brawlback's SD card: 1.9 GB needed, 0.7 GB free.",
  },
  discChecking: {
    ...atDisc,
    disc: { status: "checking", md5: null },
    job: { kind: "disc", phase: "verify", current: 2_900 * MB, total: 7_900 * MB },
  },
  discError: { ...atDisc, error: "Could not read the disc image: the file is in use." },
  needsDisc: { ...atDisc, disc: { status: "none", md5: null } },
  discUnlisted: {
    ...atDisc,
    status: "discUnlisted",
    disc: { status: "unlisted", md5: "52ce7160ced2505ad5e397477d0ea4fe" },
  },
  ready: done,
  // A search whose link to Brawlback's server dropped: its words show as an error.
  readyRetrying: { ...done, connection: "retrying", online: null, error: "Lost the connection to Brawlback's server." },
  readyAvatarLongName: {
    ...done,
    account: {
      ...account,
      displayName: "Sarah of the very long Brawlback display name that does not fit",
      // A broken picture hides itself; a real one shows as a 22 px circle.
      avatarUrl:
        "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg'%3E%3Crect width='100%25' height='100%25' fill='%23f65098'/%3E%3C/svg%3E",
    },
    online: 1204,
  },
  off: { ...done, status: "off", enabled: false, connection: "off", online: null },
  // Brawlback's latest Dolphin is installed and refuses this launcher's tickets: its own words are the error.
  outdated: {
    ...done,
    status: "outdated",
    connection: "off",
    online: null,
    error: "Unsupported launch ticket version 1 (this build reads version 2).",
  },
};

const card =
  (state: BrawlbackState, emissary = false, flash = false) =>
  () =>
    (
      <div style={{ width: 640, padding: 16 }}>
        <BrawlbackSettingView
          state={state}
          crossplay={state.enabled}
          emissary={emissary}
          onConnect={noop}
          onCancelConnect={noop}
          onDisconnect={noop}
          onRetry={noop}
          onCancelJob={noop}
          onRemove={noop}
          onOpenFolder={noop}
          onOpenSite={noop}
          onChooseDisc={noop}
          onCrossplay={noop}
          hideOnHome={false}
          onHideOnHome={noop}
          latency={{ delay: null, buffer: null, maxPing: 150 }}
          onLatency={noop}
          flash={flash}
        />
      </div>
    );

/** This platform has no Brawlback release: no card at all. */
export const Unsupported = card(states.unsupported);
export const SignedOut = card(states.signedOut);
/** Home's Brawlback button brought the player here: the card flashes (reload the story to see it again). */
export const SignedOutFlash = card(states.signedOut, false, true);
export const SignedOutAfterDisconnect = card(states.signedOutAfterDisconnect);
export const SignedOutError = card(states.signedOutError);
export const SigningIn = card(states.signingIn);
export const SetUpDolphinDownloading = card(states.dolphinDownloading);
export const SetUpDolphinUnpacking = card(states.dolphinUnpacking);
export const SetUpDolphinError = card(states.dolphinError);
export const SetUpDolphinCancelled = card(states.dolphinCancelled);
export const SetUpCardDownloading = card(states.cardDownloading);
export const SetUpCardCopying = card(states.cardCopying);
export const SetUpCardVerifying = card(states.cardVerifying);
export const SetUpCardError = card(states.cardError);
export const SetUpDiscChecking = card(states.discChecking);
export const SetUpDiscError = card(states.discError);
export const NeedsDisc = card(states.needsDisc);
export const DiscUnlisted = card(states.discUnlisted);
/** Set up: the account with Disconnect, what is installed, the switch and Open folder. */
export const Ready = card(states.ready);
export const ReadyServerError = card(states.readyRetrying);
export const ReadyAvatarAndLongName = card(states.readyAvatarLongName);
export const Off = card(states.off);
/** A newer Brawlback release installs itself: two words and the bar. */
export const Updating = card(states.updating);
/** Brawlback's Dolphin refuses this launcher's tickets: its own words, no switch; Retry looks again. */
export const Outdated = card(states.outdated);
/** With EmissaryRecomp picked too: the same (none of Brawlback's matches is played then). */
export const OutdatedWithEmissaryRecomp = card(states.outdated, true);

/** Play Project+ with says EmissaryRecomp: under the switch, that Brawlback's matches don't use it. */
export const ReadyWithEmissaryRecomp = card(states.ready, true);
/** The switch is off: EmissaryRecomp plays every match, so nothing about it. */
export const OffWithEmissaryRecomp = card(states.off, true);
export const SetUpWithEmissaryRecomp = card(states.cardDownloading, true);
/** No account connected: nothing about EmissaryRecomp. */
export const SignedOutWithEmissaryRecomp = card(states.signedOut, true);

const picker = (value: "dolphin" | "emissary", brawlback: boolean) => () =>
  (
    <div style={{ width: 640, padding: 16 }}>
      <PlayProjectPlusWithView value={value} emissary={null} brawlback={brawlback} onChange={noop} onSetUp={noop} />
    </div>
  );

/** Settings > Game's picker while Unranked also searches Brawlback: the same sentence under EmissaryRecomp. */
export const PickerEmissaryRecompPicked = picker("emissary", true);
/** Dolphin is the pick: nothing of Brawlback. */
export const PickerDolphinPicked = picker("dolphin", true);
