import type { LinkedAccount } from "@accounts/tournament_types";
import Paper from "@mui/material/Paper";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";

import { DEV_BADGE, STAR_BADGE, STORY_ICONS, TROPHY_BADGE } from "@/components/name_badges/story_badges";
import { useConnections } from "@/lib/connections/use_connections";
import { useAccount } from "@/lib/hooks/use_account";
import { createServiceProvider } from "@/services";
import type { DiscordLink, PlayerProfile, TwitchLink } from "@/services/backend/types";
import type { Services } from "@/services/types";
import { useGameAssets } from "@/styles/game_theme";

import styles from "./profile.module.css";
import { EditPencil, OwnAccountButtons, ProfileButtons, ProfileCorner } from "./profile_dialog";
import { ProfileView } from "./profile_view";

export default {
  title: "components/ProfileView",
  argTypes: {},
};

const gold: PlayerProfile = {
  uid: "them",
  displayName: "SonderMeaning",
  connectCode: "SOND#810",
  link: "https://brawlonline.net/profile/sond-810",
  ranked: {
    rank: { tier: "gold", division: 2 },
    rating: 1523.44,
    setsPlayed: 54,
    setsToPlace: 0,
    wins: 34,
    losses: 20,
    position: 12,
    rankedPlayers: 340,
  },
};

const STOCKS = Object.fromEntries(["fox", "falco"].map((c) => [c, { file: `stocks/${c}.png` }]));

/** As the dialog shows it (the dialog's paper, padding and X, with the player's own pencil beside it). */
const Frame = ({
  edit,
  stocks = false,
  children,
}: {
  edit?: React.ReactNode;
  /** Stock icons for the mains, as with a disc set up (the Storybook build has no extracted assets to show). */
  stocks?: boolean;
  children: React.ReactNode;
}) => {
  useEffect(() => {
    if (stocks) {
      useGameAssets.getState().setState({ manifest: { stocks: STOCKS } } as any);
    }
  }, [stocks]);
  return (
    <Paper sx={{ width: 444 }}>
      <div className={styles.dialog}>
        <ProfileCorner edit={edit} onClose={() => undefined} />
        {children}
      </div>
    </Paper>
  );
};

const Buttons = () => <ProfileButtons ignored={false} onMessage={() => undefined} onIgnore={() => undefined} />;

/** Someone else's profile: Message and Ignore user, and the web page. */
export const Placed = () => (
  <Frame>
    <ProfileView profile={gold} actions={<Buttons />} onCopyLink={() => undefined} />
  </Frame>
);

/** A higher rank held before: its badge after the rank. */
export const Peak = () => (
  <Frame>
    <ProfileView
      profile={{ ...gold, ranked: { ...gold.ranked, peakRank: { tier: "diamond", division: 3 } } }}
      actions={<Buttons />}
      onCopyLink={() => undefined}
    />
  </Frame>
);

/** The top tier has no division. */
export const Legendary = () => (
  <Frame>
    <ProfileView
      profile={{
        ...gold,
        displayName: "Lucas",
        connectCode: "LUCA#5",
        link: "https://brawlonline.net/profile/luca-5",
        ranked: { ...gold.ranked, rank: { tier: "legendary", division: null }, rating: 2291.7, position: 1 },
      }}
      onCopyLink={() => undefined}
    />
  </Frame>
);

const placing: PlayerProfile = {
  ...gold,
  displayName: "newbie",
  connectCode: "NEWB#1",
  link: "https://brawlonline.net/profile/newb-1",
  ranked: {
    ...gold.ranked,
    rank: null,
    rating: null,
    setsPlayed: 2,
    setsToPlace: 3,
    wins: 1,
    losses: 1,
    position: null,
  },
};

const Account = ({ activate = false, verify = false }: { activate?: boolean; verify?: boolean }) => (
  <OwnAccountButtons activate={activate} verify={verify} ruled={activate} onOpen={() => undefined} />
);

/**
 * The player's own while placing: the rating is ????, no position, no Message or Ignore; the pencil beside the X,
 * and Switch account and Log out under the web link (the header's name opens it).
 */
export const Placing = () => (
  <Frame edit={<EditPencil glow={false} onClick={() => undefined} />}>
    <ProfileView profile={placing} onCopyLink={() => undefined} />
    <Account />
  </Frame>
);

/** The player's own, before they have ever clicked the pencil on this client: it glows gold. */
export const OwnFirstTime = () => (
  <Frame edit={<EditPencil glow={true} onClick={() => undefined} />}>
    <ProfileView profile={placing} onCopyLink={() => undefined} />
    <Account />
  </Frame>
);

/** The player's own before online play is set up and the email verified: no code, no web page. */
export const OwnNotActivated = () => (
  <Frame edit={<EditPencil glow={false} onClick={() => undefined} />}>
    <ProfileView profile={{ ...placing, displayName: "brandnew", connectCode: "", link: null }} />
    <Account activate={true} verify={true} />
  </Frame>
);

/** Never played Ranked. */
export const NotRanked = () => (
  <Frame>
    <ProfileView
      profile={{
        ...gold,
        displayName: "just joined",
        connectCode: "JUST#77",
        link: "https://brawlonline.net/profile/just-77",
        ranked: {
          ...gold.ranked,
          rank: null,
          rating: null,
          setsPlayed: 0,
          setsToPlace: 5,
          wins: 0,
          losses: 0,
          position: null,
        },
      }}
      actions={<Buttons />}
    />
  </Frame>
);

/** Mains (the primary first), a country and social media accounts. Stock icons need a disc: here name tags. */
export const Customized = () => (
  <Frame>
    <ProfileView
      profile={{
        ...gold,
        mains: ["fox", "falco", "random"],
        country: "se",
        socials: [
          { platform: "discord", handle: "sonder", display: "sonder", url: null },
          {
            platform: "startgg",
            handle: "user/1a2b3c4d",
            display: "Sonder",
            url: "https://www.start.gg/user/1a2b3c4d",
          },
          { platform: "twitch", handle: "sonder", display: "@sonder", url: "https://twitch.tv/sonder" },
        ],
      }}
      actions={<Buttons />}
      onCopyLink={() => undefined}
    />
  </Frame>
);

/**
 * Badges an admin gave, before the name (Dev on hover), and a custom main icon, the primary main: first of the mains,
 * the player's own after it (docs/design/profiles.md §10).
 */
export const Badges = () => (
  <Frame stocks={true}>
    <ProfileView
      profile={{
        ...gold,
        mains: ["fox", "falco"],
        country: "se",
        badges: [DEV_BADGE, TROPHY_BADGE, { ...STAR_BADGE, places: ["chat"] }],
        mainIcon: STORY_ICONS.heart,
        mainIconLabel: "Heart",
      }}
      actions={<Buttons />}
      onCopyLink={() => undefined}
    />
  </Frame>
);

/** The player's own connections, for edit mode's Twitch, Discord and start.gg rows (nothing connects here). */
const Connections = ({
  twitch = null,
  discord = null,
  startgg = null,
  children,
}: {
  twitch?: TwitchLink["linked"];
  discord?: DiscordLink["linked"];
  startgg?: LinkedAccount | null;
  children: React.ReactNode;
}) => {
  const [{ ServiceProvider, client }] = useState(() => {
    useAccount.setState({ user: { uid: "them" } } as any);
    useConnections.setState({
      links: { available: ["startgg"], links: startgg ? [startgg] : [], requests: [], declined: 0 },
    });
    const services = {
      notificationService: { showError: () => undefined },
      backendService: {
        fetchTwitchLink: async () => ({ available: true, linked: twitch, handle: null }),
        fetchDiscordLink: async () => ({ available: true, linked: discord }),
      },
    } as unknown as Services;
    return { ...createServiceProvider({ services }), client: new QueryClient() };
  });
  return (
    <QueryClientProvider client={client}>
      <ServiceProvider>{children}</ServiceProvider>
    </QueryClientProvider>
  );
};

/** Edit mode on the player's own profile (nothing is saved here). */
export const Editing = () => (
  <Connections>
    <Frame>
      <ProfileView
        profile={{ ...gold, mains: ["marth"], country: null, socials: [] }}
        editing={{ rename: async () => undefined, save: async () => undefined }}
        onCopyLink={() => undefined}
      />
    </Frame>
  </Connections>
);

const TYPED_DISCORD: PlayerProfile["socials"] = [
  { platform: "discord", handle: "sonder", display: "sonder", url: null, unverified: true },
];

/** A Discord username typed before Discord could be connected: the logo's tooltip says it is unverified. */
export const TypedDiscord = () => (
  <Frame>
    <ProfileView profile={{ ...gold, socials: TYPED_DISCORD }} actions={<Buttons />} onCopyLink={() => undefined} />
  </Frame>
);

/** Edit mode with a typed Discord username: the row is Connect account, as with none. */
export const EditingTypedDiscord = () => (
  <Connections>
    <Frame>
      <ProfileView
        profile={{ ...gold, mains: ["marth"], country: null, socials: TYPED_DISCORD }}
        editing={{ rename: async () => undefined, save: async () => undefined }}
        onCopyLink={() => undefined}
      />
    </Frame>
  </Connections>
);

/** Edit mode with Twitch, Discord and start.gg connected. */
export const EditingConnected = () => (
  <Connections
    twitch={{ login: "sonder", displayName: "Sonder" }}
    discord={{ id: "8", username: "sonder", globalName: "Sonder", avatar: null }}
    startgg={{
      platform: "startgg",
      id: "42",
      name: "Sonder",
      slug: "user/1a2b3c4d",
      url: "https://www.start.gg/user/1a2b3c4d",
      manage: false,
      linkedAt: "2027-01-01T00:00:00Z",
    }}
  >
    <Frame>
      <ProfileView
        profile={{ ...gold, mains: ["marth"], country: null, socials: [] }}
        editing={{ rename: async () => undefined, save: async () => undefined }}
        onCopyLink={() => undefined}
      />
    </Frame>
  </Connections>
);

/** Edit mode with a custom main icon: it stays first; the picker edits only the player's own mains. */
export const EditingWithMainIcon = () => (
  <Connections>
    <Frame stocks={true}>
      <ProfileView
        profile={{ ...gold, mains: ["fox", "falco"], country: "se", socials: [], mainIcon: STORY_ICONS.heart }}
        editing={{ rename: async () => undefined, save: async () => undefined }}
        onCopyLink={() => undefined}
      />
    </Frame>
  </Connections>
);

/**
 * Every game's Ranked (docs/design/profiles.md §11): the games' pictures right of the record, the picked game's badge
 * and numbers (here every game's are Gold's). The pictures need the catalog (Project+'s logo only here).
 */
export const RankedGames = () => {
  const [selected, setSelected] = useState("");
  const games = useMemo(() => ({ selected, onPick: setSelected }), [selected]);
  return (
    <Frame stocks={true}>
      <ProfileView profile={{ ...gold, mains: ["fox"], primaryGame: "" }} games={games} actions={<Buttons />} />
    </Frame>
  );
};

/** Edit mode: the pictures pick the game the profile shows first, starred. */
export const RankedGamesEditing = () => {
  const [selected, setSelected] = useState("vbrawl-v4");
  const games = useMemo(() => ({ selected, onPick: setSelected }), [selected]);
  return (
    <Connections>
      <Frame>
        <ProfileView
          profile={{ ...gold, mains: [], primaryGame: "vbrawl-v4", socials: [] }}
          games={games}
          editing={{ rename: async () => undefined, save: async () => undefined }}
        />
      </Frame>
    </Connections>
  );
};
