import logo from "@/app/shell/images/logo.png";

import styles from "./sd_card.module.css";

/** The SD card of brawlonline.net/wii, its label in the theme's colour. */
export const SdCard = () => (
  <div className={styles.card} aria-hidden="true">
    <div className={styles.body}>
      <div className={styles.pins}>
        {Array.from({ length: 7 }, (_, i) => (
          <i key={i} />
        ))}
      </div>
      <div className={styles.label}>
        <img src={logo} alt="" draggable={false} />
        <span className={styles.name}>
          Brawl
          <br />
          Online
        </span>
      </div>
    </div>
  </div>
);
