import { PRODUCT_NAME } from "@common/product";

import styles from "./own_mark.module.css";

const [FIRST, SECOND] = PRODUCT_NAME.split(" ");

/** The product's name as the sidebar's logo has it, as small as an icon, on two lines: a mod from our own server. */
export const OwnMark = () => (
  <span className={styles.mark} role="img" aria-label={PRODUCT_NAME} data-testid="own-mark">
    <span>{FIRST}</span>
    <span>{SECOND}</span>
  </span>
);
