import AddRoundedIcon from "@mui/icons-material/AddRounded";
import ChevronRightRoundedIcon from "@mui/icons-material/ChevronRightRounded";
import IconButton from "@mui/material/IconButton";
import TextField from "@mui/material/TextField";
import { clsx } from "clsx";
import { useCallback, useEffect, useState } from "react";

import list from "@/components/tournament_beta/beta_list.module.css";
import { FighterIcon } from "@/pages/skins/fighter";
import { errorText } from "@/pages/skins/refusal";

import { OwnModTools } from "./own_mod_tools";
import { OwnModsMessages as Messages } from "./own_mods.messages";
import styles from "./own_mods.module.css";
import { loadOwnMods, useOwnMods } from "./own_mods_store";

/** The Admin box's list of the mods on our own server, the hidden ones too. Closed until it is clicked. */
export const OwnModList = () => {
  const mods = useOwnMods((s) => s.mods);
  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState("");
  const [error, setError] = useState("");
  const failed = useCallback((e: Error) => setError(errorText(e)), []);
  useEffect(() => {
    loadOwnMods().catch(failed);
  }, [failed]);

  const needle = search.trim().toLowerCase();
  const shown = (mods ?? []).filter((m) => `${m.name}\n${m.author}`.toLowerCase().includes(needle));
  return (
    <section className={list.list} data-testid="own-mod-list">
      <div className={list.head}>
        <button type="button" className={list.toggle} aria-expanded={open} onClick={() => setOpen(!open)}>
          <ChevronRightRoundedIcon className={clsx(list.arrow, open && list.arrowOpen)} fontSize="small" />
          {Messages.title()}
          <span className={list.count}>{mods?.length ?? ""}</span>
        </button>
        <IconButton
          size="small"
          aria-label={Messages.add()}
          onClick={() => useOwnMods.setState({ form: { mod: null } })}
          data-testid="own-mod-add"
        >
          <AddRoundedIcon fontSize="small" />
        </IconButton>
      </div>
      {open && mods && mods.length > 0 && (
        <div className={list.body}>
          <TextField
            size="small"
            hiddenLabel={true}
            fullWidth={true}
            className={list.search}
            placeholder={Messages.search()}
            value={search}
            inputProps={{ "aria-label": Messages.search() }}
            onChange={(e) => setSearch(e.target.value)}
          />
          <ul className={list.players}>
            {shown.map((mod) => (
              <li
                key={mod.id}
                className={clsx(list.player, mod.hidden && styles.hidden)}
                data-testid={`own-mod-${mod.id}`}
              >
                <FighterIcon kind={mod.fighter} size={22} />
                <span className={list.name}>{mod.name}</span>
                <span className={list.code}>{mod.author}</span>
                <OwnModTools mod={mod} onError={failed} />
              </li>
            ))}
          </ul>
        </div>
      )}
      {error && <p className={list.error}>{error}</p>}
    </section>
  );
};
