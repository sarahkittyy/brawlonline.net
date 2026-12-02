import { useState } from "react";

import { Tabs } from "../tabs/tabs";
import { PlayButtonsView } from "./play_buttons_view";

export default {
  title: "pages/Home/PlayButtons",
  argTypes: {},
};

const noop = () => undefined;

export const Default = () => <PlayButtonsView twosQueue={2} twosPlaying={8} onPlay={noop} />;

/** Unranked's and Ranked's ETAs beside them (hover one for its tooltip). */
export const Etas = () => (
  <PlayButtonsView etas={{ unranked: 28, ranked: null }} twosQueue={2} twosPlaying={8} onPlay={noop} />
);

const withChoice = (both: boolean, emissary = false) => (
  <PlayButtonsView
    etas={{ unranked: 28, ranked: null }}
    twosQueue={2}
    twosPlaying={8}
    queueChoice={{ both, emissary, onChange: noop }}
    onPlay={noop}
  />
);

/**
 * Brawlback's set-up is done: where Unranked searches, under its button. Both matchmakings (the switch on). Without a
 * Brawlback account, and during its set-up, Home is `Etas` above: nothing of Brawlback.
 */
export const QueueChoiceBoth = () => withChoice(true);
/** Brawl Online only (the switch off). */
export const QueueChoiceBrawlOnlineOnly = () => withChoice(false);
/** Play Project+ with says EmissaryRecomp: the sentence under the choice, in full. */
export const QueueChoiceBothWithEmissaryRecomp = () => withChoice(true, true);
/** Brawl Online only: EmissaryRecomp plays every match, so no sentence. */
export const QueueChoiceBrawlOnlineOnlyWithEmissaryRecomp = () => withChoice(false, true);

/** The choice changes as it is clicked. */
export const QueueChoiceLive = () => {
  const [both, setBoth] = useState(true);
  return (
    <PlayButtonsView
      etas={{ unranked: 28, ranked: null }}
      twosQueue={2}
      twosPlaying={8}
      queueChoice={{ both, emissary: true, onChange: setBoth }}
      onPlay={noop}
    />
  );
};

/** Three-digit counts: the widest they get in practice. */
export const BigCounts = () => <PlayButtonsView twosQueue={23} twosPlaying={148} onPlay={noop} />;

/** Logged out, or the room list not read yet: the counts' space is kept, empty. */
export const CountsUnknown = () => <PlayButtonsView onPlay={noop} />;

/** As Home shows them: right after the Overview tab (home_page.tsx's TabRow). */
export const BesideTheTabs = () => (
  <div style={{ display: "flex", alignItems: "flex-start", gap: 8 }}>
    <Tabs value="overview" tabs={[{ id: "overview", label: "Overview" }]} />
    <PlayButtonsView twosQueue={2} twosPlaying={8} onPlay={noop} />
  </div>
);

/** Play ranked was clicked and the game is being started (or asked). */
export const StartingRanked = () => <PlayButtonsView twosQueue={0} twosPlaying={4} starting="ranked" onPlay={noop} />;
