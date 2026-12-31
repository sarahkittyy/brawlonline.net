import React from "react";

import { ExternalLink as A } from "@/components/external_link";

import { SettingSearchItem } from "../settings_kit";
import type { Credit } from "./credits";
import { BRAWLBACK_CONTRIBUTORS, BRAWLBACK_URL, BUILT_ON, THANKS, WII_PORT } from "./credits";
import { CreditsPageMessages as Messages } from "./credits_page.messages";
import styles from "./credits_page.module.css";

const CreditList = ({ credits, children }: { credits: Credit[]; children?: React.ReactNode }) => (
  <ul className={styles.list}>
    {credits.map((c) => (
      <li key={c.name}>
        <A className={styles.link} href={c.url}>
          {c.name}
        </A>
        {c.note && <span className={styles.note}> ({c.note})</span>}
      </li>
    ))}
    {children}
  </ul>
);

export const CreditsPage = React.memo(() => {
  return (
    <SettingSearchItem className={styles.container}>
      {/* (The page's name is the section's, over this.) */}
      <div>{Messages.brawlbackIntro()}</div>
      <div className={styles.names}>
        {BRAWLBACK_CONTRIBUTORS.map((c) => (
          <A key={c.name} className={styles.link} href={c.url}>
            {c.name}
          </A>
        ))}
      </div>
      <div className={styles.names}>
        <A className={styles.link} href={BRAWLBACK_URL}>
          github.com/Brawlback-Team
        </A>
      </div>
      <h3 className={styles.subheading}>{Messages.thanksTo()}</h3>
      <CreditList credits={THANKS} />
      <h3 className={styles.subheading}>{Messages.alsoBuiltOn()}</h3>
      <CreditList credits={BUILT_ON}>
        <li>
          {WII_PORT.map((c, i) => (
            <React.Fragment key={c.name}>
              {i > 0 && ` ${Messages.and()} `}
              <A className={styles.link} href={c.url}>
                {c.name}
              </A>
            </React.Fragment>
          ))}{" "}
          {Messages.wiiPort()}
        </li>
      </CreditList>
    </SettingSearchItem>
  );
});
