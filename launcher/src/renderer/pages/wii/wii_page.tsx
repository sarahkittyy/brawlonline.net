import CheckroomIcon from "@mui/icons-material/Checkroom";
import LandscapeIcon from "@mui/icons-material/Landscape";
import MusicNoteIcon from "@mui/icons-material/MusicNote";
import SdCardOutlinedIcon from "@mui/icons-material/SdCardOutlined";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import LinearProgress from "@mui/material/LinearProgress";
import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import type { ReactNode } from "react";
import { useEffect, useId } from "react";
import { useNavigate } from "react-router-dom";

import { useAccount } from "@/lib/hooks/use_account";
import { useLoginModal } from "@/lib/hooks/use_login_modal";

import type { SkinsTab } from "../skins/skins_store";
import { useSkinsView } from "../skins/skins_store";
import { SdCard } from "./sd_card";
import { useCustomization } from "./use_customization";
import { WiiPageMessages as Messages } from "./wii_page.messages";
import styles from "./wii_page.module.css";
import { cancelCard, choose, makeCard, makeCardIn, refreshAbout, useWii } from "./wii_store";

type RowProps = { label: string; note: ReactNode; on: boolean; disabled: boolean; onChange: (on: boolean) => void };

const Row = ({ label, note, on, disabled, onChange }: RowProps) => {
  const id = useId();
  return (
    <div className={styles.row}>
      <div className={styles.text}>
        <label htmlFor={id} className={styles.name}>
          {label}
        </label>
        <span className={styles.note}>{note}</span>
      </div>
      <Switch id={id} checked={on} disabled={disabled} onChange={(_, now) => onChange(now)} />
    </div>
  );
};

const TABS: { tab: SkinsTab; name: () => string; Icon: typeof CheckroomIcon }[] = [
  { tab: "characters", name: Messages.skins, Icon: CheckroomIcon },
  { tab: "stages", name: Messages.stages, Icon: LandscapeIcon },
  { tab: "music", name: Messages.music, Icon: MusicNoteIcon },
];

/** How many skins, stages and songs are on, each opening its tab of the Skins page. */
const Customization = () => {
  const counts = useCustomization();
  const navigate = useNavigate();
  return (
    <span className={styles.counts}>
      {TABS.filter(({ tab }) => counts[tab] !== undefined).map(({ tab, name, Icon }) => (
        <Tooltip key={tab} title={name()}>
          <button
            type="button"
            aria-label={`${name()}: ${counts[tab]}`}
            onClick={() => {
              useSkinsView.getState().show({ tab, openMod: null });
              navigate("/main/skins");
            }}
          >
            <Icon />
            {counts[tab]}
          </button>
        </Tooltip>
      ))}
    </span>
  );
};

/**
 * Makes a Project+ SD card for a real Wii (docs/wii.md): with Brawl Online or without, with less input lag or
 * Project+'s own, with the player's skins, stages and music or without.
 */
export const WiiPage = () => {
  const { about, online, lessLag, custom, progress, made, error, wrongFormat } = useWii();
  const uid = useAccount((store) => store.user?.uid);
  const playCode = useAccount((store) => store.userData?.playKey?.connectCode);
  const logIn = useLoginModal((store) => store.openModal);
  const making = progress !== null;
  const available = !about || about.version !== null;
  const withOnline = online && available;

  // (Again after a login: the card is signed in as that account.)
  useEffect(() => void refreshAbout(), [uid, playCode]);

  const onlineNote = !available
    ? Messages.comingSoon()
    : !withOnline
    ? Messages.offlineOnly()
    : [Messages.onlinePlay(), uid && about?.code].filter(Boolean).join(" · ");
  return (
    <div className={styles.page} data-testid="wii-page">
      <h1 className={styles.title}>{Messages.wii()}</h1>
      <div className={styles.panel}>
        <SdCard />
        <div className={styles.choices}>
          <Row
            label={Messages.brawlOnline()}
            note={onlineNote}
            on={withOnline}
            disabled={making || !available}
            onChange={(on) => choose({ online: on })}
          />
          {about?.version && withOnline && !uid && (
            <div className={styles.row}>
              <span className={styles.name}>{Messages.yourAccount()}</span>
              <Button size="small" variant="outlined" disabled={making} onClick={logIn}>
                {Messages.logIn()}
              </Button>
            </div>
          )}
          <Row
            label={Messages.lessLag()}
            note={lessLag ? Messages.faster() : Messages.ownLag()}
            on={lessLag}
            disabled={making}
            onChange={(on) => choose({ lessLag: on })}
          />
          <Row
            label={Messages.customization()}
            note={<Customization />}
            on={custom}
            disabled={making}
            onChange={(on) => choose({ custom: on })}
          />
          <div className={styles.action}>
            {making ? (
              <>
                <LinearProgress variant="determinate" value={progress * 100} className={styles.progress} />
                <span className={styles.percent}>{Math.floor(progress * 100)}%</span>
                <Button color="inherit" onClick={cancelCard}>
                  {Messages.cancel()}
                </Button>
              </>
            ) : (
              <Button
                variant="contained"
                startIcon={<SdCardOutlinedIcon />}
                disabled={!about}
                onClick={() => void makeCard()}
                data-testid="wii-make"
              >
                {Messages.make()}
              </Button>
            )}
          </div>
        </div>
      </div>
      {wrongFormat && (
        <Alert
          severity="warning"
          className={styles.result}
          action={
            <Button color="inherit" size="small" onClick={() => void makeCardIn(wrongFormat.folder)}>
              {Messages.makeAnyway()}
            </Button>
          }
        >
          {Messages.wrongFormat(wrongFormat.format)}
        </Alert>
      )}
      {error && (
        <Alert severity="warning" className={styles.result}>
          {error}
        </Alert>
      )}
      {made && (
        <Alert
          severity="success"
          className={styles.result}
          action={
            <Button color="inherit" size="small" onClick={() => void window.launcher.shell.openPath(made.folder)}>
              {Messages.openFolder()}
            </Button>
          }
        >
          <div>{Messages.made(made.skins)}</div>
          <div>{Messages.openInChannel(made.online ? Messages.brawlOnline() : "Project+")}</div>
          {made.leftOut.length > 0 && <div>{Messages.leftOut(made.leftOut)}</div>}
          <div className={styles.folder}>{made.folder}</div>
        </Alert>
      )}
      <p className={styles.credit}>{Messages.credit()}</p>
    </div>
  );
};
