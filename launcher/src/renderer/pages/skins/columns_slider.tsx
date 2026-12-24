import ViewModuleOutlinedIcon from "@mui/icons-material/ViewModuleOutlined";
import Slider from "@mui/material/Slider";
import Tooltip from "@mui/material/Tooltip";

import { useLocalStorage } from "@/lib/hooks/use_local_storage";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

export const SKINS_COLUMNS_KEY = "skins-columns-v3";
export const SKINS_COLUMNS_MIN = 2;
export const SKINS_COLUMNS_MAX = 10;
export const SKINS_COLUMNS_DEFAULT = 5;

export const useSkinsColumns = () => {
  const [raw, setRaw] = useLocalStorage<number>(SKINS_COLUMNS_KEY, SKINS_COLUMNS_DEFAULT);
  const value = Number.isFinite(raw)
    ? Math.min(SKINS_COLUMNS_MAX, Math.max(SKINS_COLUMNS_MIN, Math.round(raw)))
    : SKINS_COLUMNS_DEFAULT;
  return [value, setRaw] as const;
};

export const ColumnsSlider = ({ value, onChange }: { value: number; onChange: (next: number) => void }) => (
  <Tooltip title={Messages.columns()} placement="top" disableInteractive={true}>
    <div className={styles.columnsSlider} data-testid="skins-columns-slider">
      <ViewModuleOutlinedIcon className={styles.columnsIcon} fontSize="small" />
      <Slider
        size="small"
        min={SKINS_COLUMNS_MIN}
        max={SKINS_COLUMNS_MAX}
        step={1}
        marks={true}
        value={value}
        aria-label={Messages.columns()}
        onChange={(_, next) => {
          if (typeof next === "number") {
            onChange(next);
          }
        }}
        className={styles.columnsTrack}
      />
      <span className={styles.columnsValue}>{value}</span>
    </div>
  </Tooltip>
);
