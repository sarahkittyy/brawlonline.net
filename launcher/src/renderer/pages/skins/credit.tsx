import OpenInNewIcon from "@mui/icons-material/OpenInNew";
import type { CreditGroup } from "@skins/types";

import { ExternalLink } from "@/components/external_link";

import { Credits } from "./credits";
import creditsStyles from "./credits.module.css";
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

type AuthorProps = { name: string; page: string | null | undefined; credits: CreditGroup[] | undefined };

/** Who made it, a link to their GameBanana page once that is known; and everyone it credits, over "Credits". */
export const Author = ({ name, page, credits = [] }: AuthorProps) => {
  // (Many credit only who uploaded it: nothing the name beside it doesn't say.)
  const others = credits.some((g) => g.people.some((p) => p.name !== name));
  return (
    <div className={creditsStyles.row}>
      <div className={styles.author}>
        {page ? (
          <ExternalLink className={styles.credit} href={page} title={Messages.openInBrowser()}>
            {name}
          </ExternalLink>
        ) : (
          name
        )}
      </div>
      {others && <Credits groups={credits} />}
    </div>
  );
};
