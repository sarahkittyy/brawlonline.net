import BlockIcon from "@mui/icons-material/Block";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import RestartAltIcon from "@mui/icons-material/RestartAlt";
import VerifiedIcon from "@mui/icons-material/Verified";
import WifiOffIcon from "@mui/icons-material/WifiOff";
import Tooltip from "@mui/material/Tooltip";
import type { ListingChecked } from "@skins/types";
import { clsx } from "clsx";

import { StagesMessages } from "../stages/stages_page.messages";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

/** `text`: with its words beside it (a skin's own page), else on hover. */
type MarkProps = { text?: boolean; testId?: string };

const withText = (label: string, icon: React.ReactElement, text?: boolean, tone?: string) =>
  text ? (
    <span className={clsx(styles.markLine, tone)}>
      {icon}
      {label}
    </span>
  ) : (
    <Tooltip title={label}>
      <span className={clsx(styles.mark, tone)} role="img" aria-label={label}>
        {icon}
      </span>
    </Tooltip>
  );

export const VerifiedMark = ({ text }: MarkProps) =>
  withText(Messages.verified(), <VerifiedIcon data-testid="listing-verified" />, text, styles.good);

export const OfflineMark = ({ text, testId = "skin-offline-only" }: MarkProps) =>
  withText(Messages.offlineOnly(), <WifiOffIcon data-testid={testId} />, text, styles.warn);

/** What of the page a mark is about. */
type Of = "skins" | "stages" | "music";

export const UnusableMark = ({
  text,
  testId = "skin-unusable",
  of = "skins",
}: MarkProps & { of?: "skins" | "stages" }) =>
  withText(
    of === "stages" ? StagesMessages.noStage() : Messages.cantUse(),
    <BlockIcon data-testid={testId} />,
    text,
    styles.bad,
  );

export const clientSideText = (of: Of = "skins") =>
  ({ skins: Messages.clientSide, stages: Messages.onlyYouSee, music: Messages.onlyYouHear }[of]());

/**
 * Only this machine shows the player's skins (and those of players who have the same ones on) and stages, and plays
 * their music.
 */
export const ClientSideMark = ({ text, of }: MarkProps & { of?: Of }) =>
  withText(clientSideText(of), <PersonOutlineIcon data-testid="skin-client-side" />, text);

/** Turned on or off since the page opened: it changes at the next game start. */
export const NextStartMark = ({ name, text }: MarkProps & { name: string }) =>
  withText(Messages.nextStart(name), <RestartAltIcon data-testid="skin-next-start" />, text, styles.accent);

type CheckedProps = MarkProps & { checked: ListingChecked | null; of?: "skins" | "stages" };

/** What our own check found of a mod in the list. */
export const CheckedMark = ({ checked, text, of }: CheckedProps) => {
  switch (checked) {
    case "verified":
      return <VerifiedMark text={text} />;
    case "offline":
      return <OfflineMark text={text} testId="listing-offline" />;
    case "unusable":
      return <UnusableMark text={text} testId="listing-unusable" of={of} />;
    default: // (partly: opening the mod shows which costumes)
      return null;
  }
};
