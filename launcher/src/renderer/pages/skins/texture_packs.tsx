import { formatBytes } from "@common/disk_space";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import DownloadIcon from "@mui/icons-material/Download";
import FolderOpenIcon from "@mui/icons-material/FolderOpen";
import HdIcon from "@mui/icons-material/Hd";
import TextureIcon from "@mui/icons-material/Texture";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import LinearProgress from "@mui/material/LinearProgress";
import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import type { BrawlBuild, HdTexturesState, TexturePack } from "@skins/types";
import { useCallback, useEffect, useState } from "react";

import { BuildSelect } from "./build_select";
import { PPLUS } from "./builds";
import { mayRemove } from "./profiles/profiles_store";
import { errorText } from "./refusal";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import { useSkinsView } from "./skins_store";

type Props = {
  builds: BrawlBuild[];
  /** How many were brought in: the list is read again when it changes. */
  added: number;
};

/**
 * Packs of custom textures (docs/design/skins.md §4), each with a switch: the games' HD textures, each
 * installed in one click, and the player's own, brought in with the page's import for the game picked here. They show in Dolphin,
 * replays and EmissaryRecomp from the next game start.
 */
export const TexturePacks = ({ builds, added }: Props) => {
  const { build, show } = useSkinsView();
  const [packs, setPacks] = useState<TexturePack[]>([]);
  const [hd, setHd] = useState<HdTexturesState[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    const [games, own] = await Promise.all([window.launcher.skins.hdTextures(), window.launcher.skins.texturePacks()]);
    setHd(games);
    setPacks(own);
  }, []);

  useEffect(() => {
    return window.launcher.skins.onHdTexturesProgress((of, progress) => {
      setHd((all) => all && all.map((h) => (h.build === of ? { ...h, progress } : h)));
      if (progress.state !== "installing") {
        void refresh();
      }
    });
  }, [refresh]);

  useEffect(() => void refresh(), [refresh, added]);

  const run = (work: Promise<unknown>) => {
    setError(null);
    return work.catch((e: Error) => setError(errorText(e))).then(refresh);
  };

  const removePack = async (pack: TexturePack) => {
    if (await mayRemove("textures", [`${pack.folder}/${pack.name}`])) {
      await run(window.launcher.skins.removeTexturePack(pack));
    }
  };

  if (!hd) {
    return null;
  }
  const games = [PPLUS, ...builds];
  const gameName = (id: string) => games.find((b) => b.id === id)?.name ?? id;
  /** Until they are installed, a game's HD textures are only a small button over the list. */
  const isListed = (h: HdTexturesState) => h.installed || h.progress.state === "installing";
  const listed = hd.filter(isListed);
  const offered = hd.filter((h) => !isListed(h) && games.some((b) => b.id === h.build));

  return (
    <div className={styles.textures} data-testid="texture-packs">
      {(builds.length > 0 || offered.length > 0) && (
        <div className={styles.filters}>
          {builds.length > 0 && (
            <BuildSelect value={build} builds={builds} onChange={(b) => show({ build: b })} testId="texture-build" />
          )}
          {offered.map((h) => (
            <Tooltip
              key={h.build}
              title={h.progress.state === "error" ? Messages.retry() : Messages.install()}
              describeChild={true}
            >
              <Button
                size="small"
                variant="outlined"
                className={styles.headButton}
                startIcon={<DownloadIcon />}
                onClick={() => void window.launcher.skins.installHdTextures(h.build)}
                data-testid={`hd-textures-install-${h.build}`}
              >
                {Messages.hdTextures(h.game)}
                <span className={styles.buttonSize}>{formatBytes(h.size)}</span>
              </Button>
            </Tooltip>
          ))}
        </div>
      )}
      {listed.length > 0 && (
        <div className={styles.packs}>
          {listed.map(({ build: of, game, enabled, size, progress }) => (
            <div key={of} className={styles.pack} data-testid={`hd-textures-${of}`}>
              <HdIcon className={styles.packIcon} />
              <div className={styles.packText}>
                <span className={styles.packName}>{Messages.hdTextures(game)}</span>
                {progress.state === "installing" ? (
                  <LinearProgress
                    className={styles.progress}
                    variant={progress.total > 0 ? "determinate" : "indeterminate"}
                    value={progress.total > 0 ? (100 * progress.current) / progress.total : 0}
                  />
                ) : (
                  <span className={styles.packMeta}>{formatBytes(size)}</span>
                )}
              </div>
              <div className={styles.packActions}>
                {progress.state === "installing" ? (
                  <Button size="small" onClick={() => void window.launcher.skins.cancelHdTextures(of)}>
                    {Messages.cancel()}
                  </Button>
                ) : (
                  <PackActions
                    name={Messages.hdTextures(game)}
                    enabled={enabled}
                    onToggle={(on) => void run(window.launcher.skins.setHdTextures(of, on))}
                    onRemove={() => void run(window.launcher.skins.removeHdTextures(of))}
                  />
                )}
              </div>
            </div>
          ))}
        </div>
      )}
      {hd.map(
        ({ build: of, progress }) =>
          progress.state === "error" && (
            <Alert key={of} severity="error">
              {progress.error}
            </Alert>
          ),
      )}
      {packs.length > 0 && (
        <div className={styles.packs}>
          {packs.map((pack) => (
            <div key={`${pack.folder}/${pack.name}`} className={styles.pack} data-testid="texture-pack">
              <TextureIcon className={styles.packIcon} />
              <div className={styles.packText}>
                <span className={styles.packName} title={pack.name}>
                  {pack.name}
                </span>
                <span className={styles.packFacts}>
                  <span className={styles.packMeta}>{formatBytes(pack.size)}</span>
                  {pack.build && builds.length > 0 && <span className={styles.packMeta}>{gameName(pack.build)}</span>}
                </span>
              </div>
              <div className={styles.packActions}>
                <PackActions
                  name={pack.name}
                  enabled={pack.enabled}
                  onToggle={(on) => void run(window.launcher.skins.setTexturePack(pack, on))}
                  onRemove={pack.own ? () => void removePack(pack) : undefined}
                  onOpen={() => void window.launcher.shell.openPath(pack.path)}
                />
              </div>
            </div>
          ))}
        </div>
      )}
      {error && (
        <Alert severity="error" onClose={() => setError(null)}>
          {error}
        </Alert>
      )}
    </div>
  );
};

type PackActionsProps = {
  name: string;
  enabled: boolean;
  onToggle: (on: boolean) => void;
  /** Absent: the player put it there by hand, and only they delete it. */
  onRemove?: () => void;
  onOpen?: () => void;
};

const PackActions = ({ name, enabled, onToggle, onRemove, onOpen }: PackActionsProps) => (
  <>
    <Switch size="small" checked={enabled} onChange={(_, on) => onToggle(on)} inputProps={{ "aria-label": name }} />
    {onOpen && (
      <Tooltip title={Messages.openFolder()}>
        <IconButton size="small" aria-label={Messages.openFolder()} onClick={onOpen}>
          <FolderOpenIcon fontSize="small" />
        </IconButton>
      </Tooltip>
    )}
    {onRemove && (
      <Tooltip title={Messages.remove()}>
        <IconButton size="small" aria-label={Messages.remove()} onClick={onRemove}>
          <DeleteOutlineIcon fontSize="small" />
        </IconButton>
      </Tooltip>
    )}
  </>
);
