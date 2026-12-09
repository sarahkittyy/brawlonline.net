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

const withBrawlback = (on: boolean, updating = false) => (
  <PlayButtonsView
    etas={{ unranked: 28, ranked: null }}
    twosQueue={2}
    twosPlaying={8}
    brawlback={{ on, updating, onChange: noop }}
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
/** A newer Brawlback release is being installed. */
export const BrawlbackUpdating = () => withBrawlback(true, true);

/** The button changes as it is clicked. */
export const BrawlbackLive = () => {
  const [on, setOn] = useState(true);
  return (
    <PlayButtonsView
      etas={{ unranked: 28, ranked: null }}
      twosQueue={2}
      twosPlaying={8}
      brawlback={{ on, onChange: setOn }}
      onPlay={noop}
    />
  );
};

/** A stand-in for a game's picture (the real ones come from the catalog). */
const art = (color: string) => <span style={{ display: "block", width: 22, height: 22, background: color }} />;
const pic = (key: string, color: string, players?: number) => ({ key, art: art(color), players });

/**
 * Project+, vBrawl and REX ticked on Home: Project+'s ETA, then each game's picture with its players as a badge (none
 * at 0); 2v2 keeps Project+'s counts.
 */
export const SeveralGames = () => (
  <PlayButtonsView
    etas={{ unranked: 28, ranked: 105 }}
    games={{
      unranked: [pic("pplus", "#111"), pic("vbrawl", "#b8343a", 3), pic("rex", "#7b55bc", 2)],
      ranked: [pic("pplus", "#111"), pic("vbrawl", "#b8343a", 0), pic("rex", "#7b55bc", 1)],
      twos: [pic("pplus", "#111"), pic("vbrawl", "#b8343a", 0)],
    }}
    twosQueue={2}
    twosPlaying={8}
    onPlay={noop}
  />
);

/** Cobalt X alone ticked: each row says its players in words, as Project+'s 2v2; no pictures. */
export const OneOtherGame = () => (
  <PlayButtonsView
    etas={{ unranked: 28, ranked: 105 }}
    games={{}}
    counts={{ unranked: { queue: 1, playing: 4 }, ranked: { queue: 0, playing: 2 } }}
    noEta={{ unranked: true, ranked: true }}
    twos={false}
    onPlay={noop}
  />
);

/** vBrawl and REX ticked (no Project+): no ETA, the badges; 2v2 every ticked game's players together. */
export const SeveralGamesWithoutPplus = () => (
  <PlayButtonsView
    etas={{ unranked: 28, ranked: 105 }}
    games={{
      unranked: [pic("vbrawl", "#b8343a", 3), pic("rex", "#7b55bc", 2)],
      ranked: [pic("vbrawl", "#b8343a", 0), pic("rex", "#7b55bc", 1)],
    }}
    noEta={{ unranked: true, ranked: true }}
    twosCount={0}
    onPlay={noop}
  />
);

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
