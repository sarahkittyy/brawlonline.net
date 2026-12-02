import type { BrawlbackState } from "@dolphin/brawlback/types";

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
  // Disconnect keeps what was downloaded: Remove is still there.
  signedOutAfterDisconnect: { ...base, dolphin: { installed, latest }, cardReady: true, cardBytes: 0 },
  signedOutError: { ...base, error: "Brawlback's sign-in did not answer (HTTP 503)." },
  signingIn: { ...base, status: "signingIn" },
  dolphinDownloading: { ...atDolphin, job: { kind: "dolphin", phase: "download", current: 41 * MB, total: 96 * MB } },
  dolphinUnpacking: { ...atDolphin, job: { kind: "dolphin", phase: "unpack", current: 0, total: 0 } },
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
  readyConnecting: { ...done, connection: "connecting", online: null },
  readyRetrying: { ...done, connection: "retrying", online: null, error: "Lost the connection to Brawlback's server." },
  readyNoCount: { ...done, online: null },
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
};

const card = (state: BrawlbackState) => () =>
  (
    <div style={{ width: 640, padding: 16 }}>
      <BrawlbackSettingView
        state={state}
        crossplay={state.enabled}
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
      />
    </div>
  );

/** This platform has no Brawlback release: no card at all. */
export const Unsupported = card(states.unsupported);
export const SignedOut = card(states.signedOut);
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
export const Ready = card(states.ready);
export const ReadyConnecting = card(states.readyConnecting);
export const ReadyRetrying = card(states.readyRetrying);
export const ReadyOnlineWithoutCount = card(states.readyNoCount);
export const ReadyAvatarAndLongName = card(states.readyAvatarLongName);
export const Off = card(states.off);
