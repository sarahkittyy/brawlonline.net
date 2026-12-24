import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import type { CharactersView } from "./skins_store";
import { useSkinsView } from "./skins_store";

const VIEWS: { id: CharactersView; label: () => string }[] = [
  { id: "downloaded", label: Messages.downloaded },
  { id: "install", label: Messages.install },
];

/** The Characters tab's views, first in the filters of each; `count`: the skins downloaded. */
export const CharacterViews = ({ count }: { count: number }) => {
  const { view, show } = useSkinsView();
  return (
    <div className={styles.seg}>
      {VIEWS.map(({ id, label }) => (
        <button
          key={id}
          type="button"
          aria-pressed={id === view}
          onClick={() => show({ view: id })}
          data-testid={`skins-view-${id}`}
        >
          {label()}
          {id === "downloaded" && count > 0 && <span className={styles.tabCount}>{count}</span>}
        </button>
      ))}
    </div>
  );
};
