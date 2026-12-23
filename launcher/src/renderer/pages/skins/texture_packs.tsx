import { formatBytes } from "@common/disk_space";
import CreateNewFolderOutlinedIcon from "@mui/icons-material/CreateNewFolderOutlined";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import DownloadIcon from "@mui/icons-material/Download";
import FolderOpenIcon from "@mui/icons-material/FolderOpen";
import HdIcon from "@mui/icons-material/Hd";
import TextureIcon from "@mui/icons-material/Texture";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import LinearProgress from "@mui/material/LinearProgress";
import MenuItem from "@mui/material/MenuItem";
import Select from "@mui/material/Select";
import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import type { BrawlBuild, HdTexturesProgress, HdTexturesState, ImportResult, TexturePack } from "@skins/types";
import { useCallback, useEffect, useState } from "react";

import { PPLUS } from "./builds";
import { errorText } from "./refusal";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

const ARCHIVES = ["zip", "rar", "7z"];

/**
 * Packs of custom textures (docs/design/skins.md §4), each with a switch: Project+'s HD textures, installed in one
 * click, and the player's own, a folder or an archive put in for one game. They show in Dolphin, replays and
 * EmissaryRecomp from the next game start. The costumes a pack for Project+ repaints become skins instead (`onSkins`).
 */
export const TexturePacks = ({ onSkins }: { onSkins: (result: ImportResult) => void }) => {
  const [packs, setPacks] = useState<TexturePack[]>([]);
  const [builds, setBuilds] = useState<BrawlBuild[]>([]);
  /** The game a pack is put in for. */
  const [build, setBuild] = useState(PPLUS.id);
  const [hd, setHd] = useState<HdTexturesState | null>(null);
  const [progress, setProgress] = useState<HdTexturesProgress>({ state: "idle", current: 0, total: 0 });
  const [importing, setImporting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    const [{ progress: p, ...state }, own] = await Promise.all([
      window.launcher.skins.hdTexturesState(),
      window.launcher.skins.texturePacks(),
    ]);
    setHd(state);
    setProgress(p);
    setPacks(own);
  }, []);

  useEffect(() => {
    void refresh();
    void window.launcher.skins.builds().then(setBuilds);
    return window.launcher.skins.onHdTexturesProgress((p) => {
      setProgress(p);
      if (p.state !== "installing") {
        void refresh();
      }
    });
  }, [refresh]);

  const run = (work: Promise<unknown>) => {
    setError(null);
    return work.catch((e: Error) => setError(errorText(e))).then(refresh);
  };

  const add = async (from: "file" | "folder") => {
    const picked = await window.launcher.common.showOpenDialog(
      from === "file"
        ? { properties: ["openFile"], filters: [{ name: ARCHIVES.join(", "), extensions: ARCHIVES }] }
        : { properties: ["openDirectory"] },
    );
    const path = picked.filePaths[0];
    if (picked.canceled || !path) {
      return;
    }
    setImporting(true);
    const made = window.launcher.skins.importTexturePack(path, build).then((result) => {
      if (result.added.length > 0) {
        onSkins(result);
      }
    });
    await run(made).finally(() => setImporting(false));
  };

  if (!hd) {
    return null;
  }
  const installing = progress.state === "installing";
  const gameName = (id: string) => [PPLUS, ...builds].find((b) => b.id === id)?.name ?? id;

  return (
    <div className={styles.textures} data-testid="texture-packs">
      <div className={styles.packs}>
        <div className={styles.pack} data-testid="hd-textures">
          <HdIcon className={styles.packIcon} />
          <div className={styles.packText}>
            <span className={styles.packName}>{Messages.hdTextures()}</span>
            {installing ? (
              <LinearProgress
                className={styles.progress}
                variant={progress.total > 0 ? "determinate" : "indeterminate"}
                value={progress.total > 0 ? (100 * progress.current) / progress.total : 0}
              />
            ) : (
              <span className={styles.packMeta}>{formatBytes(hd.size)}</span>
            )}
          </div>
          <div className={styles.packActions}>
            {installing ? (
              <Button size="small" onClick={() => void window.launcher.skins.cancelHdTextures()}>
                {Messages.cancel()}
              </Button>
            ) : hd.installed ? (
              <PackActions
                name={Messages.hdTextures()}
                enabled={hd.enabled}
                onToggle={(on) => void run(window.launcher.skins.setHdTextures(on))}
                onRemove={() => void run(window.launcher.skins.removeHdTextures())}
              />
            ) : (
              <Button
                variant="contained"
                startIcon={<DownloadIcon />}
                onClick={() => void window.launcher.skins.installHdTextures()}
              >
                {progress.state === "error" ? Messages.retry() : Messages.install()}
              </Button>
            )}
          </div>
        </div>
      </div>
      {progress.state === "error" && <Alert severity="error">{progress.error}</Alert>}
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
                  onRemove={pack.own ? () => void run(window.launcher.skins.removeTexturePack(pack)) : undefined}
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
      <div className={styles.packAdd}>
        {builds.length > 0 && (
          <Select
            size="small"
            className={styles.buildSelect}
            value={build}
            onChange={(e) => setBuild(e.target.value)}
            inputProps={{ "data-testid": "texture-build" }}
          >
            {[PPLUS, ...builds].map((b) => (
              <MenuItem key={b.id} value={b.id}>
                {b.name}
              </MenuItem>
            ))}
          </Select>
        )}
        <Button
          variant="outlined"
          startIcon={importing ? <CircularProgress size={16} /> : <UploadFileOutlinedIcon />}
          disabled={importing}
          onClick={() => void add("file")}
        >
          {Messages.importFile()}
        </Button>
        <Button
          variant="outlined"
          startIcon={<CreateNewFolderOutlinedIcon />}
          disabled={importing}
          onClick={() => void add("folder")}
        >
          {Messages.importFolder()}
        </Button>
      </div>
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
