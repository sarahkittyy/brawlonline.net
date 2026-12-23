import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import SearchIcon from "@mui/icons-material/Search";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

/** Finds skins or songs by name. */
export const SearchBox = ({ value, onChange }: { value: string; onChange: (text: string) => void }) => (
  <div className={styles.search}>
    <SearchIcon />
    <input
      type="text"
      value={value}
      placeholder={Messages.search()}
      aria-label={Messages.search()}
      spellCheck={false}
      onChange={(e) => onChange(e.target.value)}
      data-testid="skins-search"
    />
    {value && (
      <button type="button" aria-label={Messages.clear()} onClick={() => onChange("")}>
        <CloseRoundedIcon />
      </button>
    )}
  </div>
);
