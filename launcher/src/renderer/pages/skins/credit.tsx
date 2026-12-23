import OpenInNewIcon from "@mui/icons-material/OpenInNew";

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

/** Who made it; a link to their GameBanana page once that is known. */
export const Author = ({ name, page }: { name: string; page: string | null | undefined }) => (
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
