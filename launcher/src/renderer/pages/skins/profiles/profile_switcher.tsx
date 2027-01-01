import AddIcon from "@mui/icons-material/Add";
import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import ContentCopyIcon from "@mui/icons-material/ContentCopy";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import EditOutlinedIcon from "@mui/icons-material/EditOutlined";
import FileDownloadOutlinedIcon from "@mui/icons-material/FileDownloadOutlined";
import KeyboardArrowDownIcon from "@mui/icons-material/KeyboardArrowDown";
import MoreVertIcon from "@mui/icons-material/MoreVert";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Popover from "@mui/material/Popover";
import type { Profile, ProfilesChanged } from "@profiles/types";
import type { LibrarySkin, SkinPictures } from "@skins/types";
import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";

import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";
import { IconMenu } from "@/components/icon_menu";

import { PartCounts } from "./parts";
import { coverOf, ProfileCover } from "./profile_cover";
import { ProfilesMessages as Messages } from "./profiles.messages";
import styles from "./profiles.module.css";
import { currentProfile, loadProfiles, useProfiles } from "./profiles_store";

type Props = {
  /** The player's skins, for the covers. */
  have: ReadonlyMap<string, LibrarySkin>;
  pictures: Record<string, SkinPictures>;
  /** Asks for the skins' pictures. */
  want: (shas: string[]) => void;
  /** Runs a change of which profile is on, and shows what is on then. */
  onSwitch: (change: () => Promise<ProfilesChanged>) => Promise<void>;
  onExport: (profile: Profile) => void;
  onImport: () => void;
  onError: (e: Error) => void;
};

/** A name being changed: Enter or leaving it keeps it, Escape doesn't. */
const NameInput = ({ name, onDone }: { name: string; onDone: (name: string | null) => void }) => {
  const [value, setValue] = useState(name);
  const done = useRef(false);
  const finish = (to: string | null) => {
    if (!done.current) {
      done.current = true;
      onDone(to?.trim() || null);
    }
  };
  return (
    <input
      type="text"
      autoFocus={true}
      className={styles.nameInput}
      value={value}
      maxLength={60}
      aria-label={Messages.profileName()}
      spellCheck={false}
      onFocus={(e) => e.target.select()}
      onChange={(e) => setValue(e.target.value)}
      onBlur={() => finish(value)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") {
          finish(value);
        } else if (e.key === "Escape") {
          finish(null);
        }
      }}
    />
  );
};

/**
 * The profile that is on, beside the page's title, and the others under it (docs/design/skin-profiles.md): a click turns
 * another on, with everything the page's tabs have.
 */
export const ProfileSwitcher = ({ have, pictures, want, onSwitch, onExport, onImport, onError }: Props) => {
  const { state, switching } = useProfiles();
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [menu, setMenu] = useState<{ at: HTMLElement; profile: Profile } | null>(null);
  const [naming, setNaming] = useState<string | null>(null);
  /** The one to name once the menu is gone: it gives the focus back as it closes, which would end the naming. */
  const toName = useRef<string | null>(null);
  const [deleting, setDeleting] = useState<Profile | null>(null);
  const open = anchor !== null;

  const current = currentProfile(state);
  const skinsOf = (p: Profile) => p.on.skins.flatMap((sha) => have.get(sha) ?? []);
  // (The one that is on is as the page has it, before the launcher is asked again.)
  const covers = new Map((state?.profiles ?? []).map((p) => [p.id, skinsOf(p)]));
  if (current) {
    const on = [...have.values()].filter((s) => s.enabled || Object.keys(s.replaces ?? {}).length > 0);
    covers.set(current.id, on);
  }
  const shown = [...covers].filter(([id]) => open || id === current?.id).flatMap(([, skins]) => coverOf(skins));
  const wanted = shown.map((s) => s.sha256).join();
  useEffect(() => want(wanted ? wanted.split(",") : []), [want, wanted]);

  if (!state || !current) {
    return null;
  }

  const rename = (id: string, name: string | null) => {
    setNaming(null);
    if (name && name !== state.profiles.find((p) => p.id === id)?.name) {
      void window.launcher.profiles
        .rename(id, name)
        .then(({ state: now }) => useProfiles.setState({ state: now }), onError);
    }
  };
  /** Makes one, which is on then, and asks for its name. */
  const make = async (from?: string) => {
    await onSwitch(() => window.launcher.profiles.create(from));
    const now = useProfiles.getState().state?.current;
    if (now && now !== current.id) {
      setNaming(now);
    }
  };
  const pick = (then: (profile: Profile) => void) => () => {
    const profile = menu?.profile;
    setMenu(null);
    if (profile) {
      then(profile);
    }
  };

  return (
    <>
      <button
        type="button"
        className={styles.switcher}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`${Messages.profiles()}: ${current.name}`}
        onClick={(e) => {
          setAnchor(e.currentTarget);
          void loadProfiles();
        }}
        data-testid="profile-switcher"
      >
        <ProfileCover skins={covers.get(current.id) ?? []} pictures={pictures} size={30} />
        <span className={styles.switcherName}>{current.name}</span>
        {switching ? (
          <CircularProgress size={14} className={styles.switcherBusy} />
        ) : (
          <KeyboardArrowDownIcon className={styles.switcherArrow} />
        )}
      </button>
      <Popover
        open={open}
        anchorEl={anchor}
        onClose={() => setAnchor(null)}
        anchorOrigin={{ vertical: "bottom", horizontal: "left" }}
        transformOrigin={{ vertical: "top", horizontal: "left" }}
        slotProps={{ paper: { className: styles.paper, role: "dialog", "aria-label": Messages.profiles() } }}
      >
        <div className={styles.list} aria-busy={switching}>
          {state.profiles.map((p) => {
            const on = p.id === current.id;
            return (
              <div key={p.id} className={clsx(styles.profile, on && styles.profileOn)} data-testid="profile-row">
                {naming === p.id ? (
                  <span className={styles.pick}>
                    <ProfileCover skins={covers.get(p.id) ?? []} pictures={pictures} size={44} />
                    <NameInput name={p.name} onDone={(name) => rename(p.id, name)} />
                  </span>
                ) : (
                  <button
                    type="button"
                    className={styles.pick}
                    aria-current={on || undefined}
                    disabled={switching}
                    onClick={() => {
                      if (!on) {
                        void onSwitch(() => window.launcher.profiles.switchTo(p.id));
                      }
                      setAnchor(null);
                    }}
                  >
                    <ProfileCover skins={covers.get(p.id) ?? []} pictures={pictures} size={44} />
                    <span className={styles.about}>
                      <span className={styles.name}>{p.name}</span>
                      <PartCounts on={p.on} />
                    </span>
                    {on && <CheckRoundedIcon className={styles.check} />}
                  </button>
                )}
                <IconButton
                  size="small"
                  aria-label={Messages.more(p.name)}
                  disabled={switching}
                  onClick={(e) => setMenu({ at: e.currentTarget, profile: p })}
                >
                  <MoreVertIcon fontSize="small" />
                </IconButton>
              </div>
            );
          })}
        </div>
        <div className={styles.foot}>
          <button type="button" disabled={switching} onClick={() => void make()} data-testid="profile-new">
            <AddIcon />
            {Messages.newProfile()}
          </button>
          <button
            type="button"
            disabled={switching}
            onClick={() => {
              setAnchor(null);
              onImport();
            }}
            data-testid="profile-import"
          >
            <UploadFileOutlinedIcon />
            {Messages.import()}
          </button>
        </div>
      </Popover>
      <IconMenu
        open={menu !== null}
        anchorEl={menu?.at}
        onClose={() => setMenu(null)}
        TransitionProps={{
          onExited: () => {
            if (toName.current) {
              setNaming(toName.current);
              toName.current = null;
            }
          },
        }}
        items={[
          {
            label: Messages.rename(),
            icon: <EditOutlinedIcon fontSize="small" />,
            onClick: pick((p) => {
              toName.current = p.id;
            }),
          },
          {
            label: Messages.duplicate(),
            icon: <ContentCopyIcon fontSize="small" />,
            onClick: pick((p) => void make(p.id)),
          },
          {
            label: Messages.export(),
            icon: <FileDownloadOutlinedIcon fontSize="small" />,
            onClick: pick((p) => {
              setAnchor(null);
              onExport(p);
            }),
          },
          {
            label: Messages.delete(),
            icon: <DeleteOutlineIcon fontSize="small" />,
            disabled: state.profiles.length < 2,
            onClick: pick(setDeleting),
          },
        ]}
      />
      <ConfirmationModal
        open={deleting !== null}
        title={Messages.deleteProfile(deleting?.name ?? "")}
        confirmText={Messages.delete()}
        confirmProps={{ color: "error" }}
        onClose={() => setDeleting(null)}
        onSubmit={() => deleting && void onSwitch(() => window.launcher.profiles.remove(deleting.id))}
      >
        {Messages.deleteKeeps()}
      </ConfirmationModal>
    </>
  );
};
