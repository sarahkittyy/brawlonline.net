import OpenInNewIcon from "@mui/icons-material/OpenInNew";
import { useEffect, useState } from "react";

import { ExternalLink } from "@/components/external_link";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

/** A mod's name over its own page: a link to the page it is from, when it has one. */
export const ModName = ({ name, page }: { name: string; page: string | null }) => (
  <h2 className={styles.name}>
    {page ? (
      <ExternalLink className={styles.credit} href={page} title={Messages.openInBrowser()}>
        {name}
        <OpenInNewIcon className={styles.creditIcon} />
      </ExternalLink>
    ) : (
      name
    )}
  </h2>
);

/** Who made it; a link to their GameBanana page once that is known (`modId`: the mod's id there). */
export const Author = ({ name, modId }: { name: string; modId: string | null }) => {
  const [page, setPage] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    setPage(null);
    if (modId) {
      window.launcher.skins
        .authorPage(modId)
        .then((p) => live && setPage(p))
        // (Offline: the name alone.)
        .catch(() => undefined);
    }
    return () => {
      live = false;
    };
  }, [modId]);
  return (
    <div className={styles.author}>
      {page ? (
        <ExternalLink className={styles.credit} href={page} title={Messages.openInBrowser()}>
          {name}
        </ExternalLink>
      ) : (
        name
      )}
    </div>
  );
};
