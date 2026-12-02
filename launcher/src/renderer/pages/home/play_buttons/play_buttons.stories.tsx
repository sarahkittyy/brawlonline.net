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

const withBrawlback = (on: boolean, emissary = false, updating = false) => (
  <PlayButtonsView
    etas={{ unranked: 28, ranked: null }}
    twosQueue={2}
    twosPlaying={8}
    brawlback={{ on, emissary, updating, onChange: noop }}
    onPlay={noop}
  />
);

/**
 * Brawlback's set-up is done: its button after Unranked's ETA, on (Unranked also searches Brawlback). Where Brawlback
 * can't be used (macOS), Home is `Etas` above: nothing of Brawlback.
 */
export const BrawlbackOn = () => withBrawlback(true);
/** Off: crossed out. */
export const BrawlbackOff = () => withBrawlback(false);
/** No Brawlback account (or its set-up): crossed out; a click opens Settings > Add-ons, whose Brawlback card flashes. */
export const BrawlbackNotSetUp = () => (
  <PlayButtonsView
    etas={{ unranked: 28, ranked: null }}
    twosQueue={2}
    twosPlaying={8}
    brawlback={{ onSetUp: noop }}
    onPlay={noop}
  />
);
/** Play Project+ with says EmissaryRecomp: the sentence under the row, in full. */
export const BrawlbackOnWithEmissaryRecomp = () => withBrawlback(true, true);
/** Off: EmissaryRecomp plays every match, so no sentence. */
export const BrawlbackOffWithEmissaryRecomp = () => withBrawlback(false, true);
/** A newer Brawlback release is being installed. */
export const BrawlbackUpdating = () => withBrawlback(true, true, true);

/** The button changes as it is clicked. */
export const BrawlbackLive = () => {
  const [on, setOn] = useState(true);
  return (
    <PlayButtonsView
      etas={{ unranked: 28, ranked: null }}
      twosQueue={2}
      twosPlaying={8}
      brawlback={{ on, emissary: true, onChange: setOn }}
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
