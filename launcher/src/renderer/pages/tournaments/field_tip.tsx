import InfoOutlinedIcon from "@mui/icons-material/InfoOutlined";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import type React from "react";
import { useRef, useState } from "react";

import styles from "./tournaments.module.css";

/**
 * A setting with something worth saying about it: a small (i) at its top right corner, and the sentence shows when
 * the pointer is anywhere over the setting, not only on the (i).
 *
 * The sentence is for the field, not for its dropdown: a select's options are drawn elsewhere on the page but are
 * the field's children to React, so hovering them counted as hovering the field and the sentence stayed up over
 * the options. It opens only for a pointer on the field itself, never while the field's menu is open, and a press
 * on the field closes it.
 */
export const Tip = ({
  text,
  children,
  className,
}: {
  text: string;
  children: React.ReactElement;
  className?: string;
}) => {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  return (
    <Tooltip
      title={text}
      placement="top"
      enterDelay={150}
      disableInteractive={true}
      // (Not on focus: a select takes the focus back when its menu closes, and the sentence would stay up.)
      disableFocusListener={true}
      open={open}
      onOpen={(e) => {
        const el = box.current;
        const onField = el != null && e.target instanceof Node && el.contains(e.target);
        if (onField && !el.querySelector('[aria-expanded="true"]')) {
          setOpen(true);
        }
      }}
      onClose={() => setOpen(false)}
    >
      <span ref={box} className={clsx(styles.tip, className)} onMouseDown={() => setOpen(false)}>
        {children}
        <InfoOutlinedIcon className={styles.tipIcon} aria-label={text} />
      </span>
    </Tooltip>
  );
};
