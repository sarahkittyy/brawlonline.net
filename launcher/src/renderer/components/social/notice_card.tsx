import { PRODUCT_NAME } from "@common/product";
import CampaignRoundedIcon from "@mui/icons-material/CampaignRounded";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import { clsx } from "clsx";

import { LinkedText } from "./linked_text";
import { SocialMessages as Messages } from "./social.messages";
import styles from "./social.module.css";

/** An admin's notification, with its links and images; without `onClose`, the preview before it is sent. */
export const NoticeCard = ({ text, onClose }: { text: string; onClose?: () => void }) => (
  <div
    className={clsx(styles.invite, styles.noticeCard)}
    role={onClose ? "alertdialog" : undefined}
    data-testid="notice"
  >
    <div className={styles.noticeTitle}>
      <CampaignRoundedIcon style={{ fontSize: 18 }} />
      {PRODUCT_NAME}
    </div>
    <div className={styles.noticeText}>
      <LinkedText text={text} images={true} />
    </div>
    {onClose && (
      <button
        type="button"
        className={clsx(styles.iconButton, styles.inviteClose)}
        aria-label={Messages.dismiss()}
        onClick={onClose}
      >
        <CloseRoundedIcon style={{ fontSize: 15 }} />
      </button>
    )}
  </div>
);
