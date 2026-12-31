import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import KeyboardArrowDownIcon from "@mui/icons-material/KeyboardArrowDown";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import { useState } from "react";

import { PartCounts } from "../skins/profiles/parts";
import { ProfilesMessages } from "../skins/profiles/profiles.messages";
import { useProfiles } from "../skins/profiles/profiles_store";
import styles from "./wii_page.module.css";
import { choose, useWii } from "./wii_store";

/** Which profile of the Skins page the card is made of: the one that is on, until another is picked. */
export const ProfileSelect = ({ disabled }: { disabled: boolean }) => {
  const { state } = useProfiles();
  const picked = useWii((s) => s.profile) ?? state?.current;
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const profile = state?.profiles.find((p) => p.id === picked);
  if (!state || !profile || state.profiles.length < 2) {
    return null;
  }
  return (
    <>
      <button
        type="button"
        className={styles.profile}
        aria-haspopup="menu"
        aria-expanded={anchor !== null}
        aria-label={`${ProfilesMessages.profiles()}: ${profile.name}`}
        disabled={disabled}
        onClick={(e) => setAnchor(e.currentTarget)}
        data-testid="wii-profile"
      >
        <span>{profile.name}</span>
        <KeyboardArrowDownIcon />
      </button>
      <Menu
        open={anchor !== null}
        anchorEl={anchor}
        onClose={() => setAnchor(null)}
        anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
        transformOrigin={{ vertical: "top", horizontal: "right" }}
      >
        {state.profiles.map((p) => (
          <MenuItem
            key={p.id}
            selected={p.id === profile.id}
            onClick={() => {
              setAnchor(null);
              choose({ profile: p.id === state.current ? null : p.id });
            }}
          >
            <span className={styles.profileOption}>
              <span>{p.name}</span>
              <PartCounts on={{ ...p.pplus, textures: [] }} />
            </span>
            {p.id === profile.id && <CheckRoundedIcon fontSize="small" />}
          </MenuItem>
        ))}
      </Menu>
    </>
  );
};
