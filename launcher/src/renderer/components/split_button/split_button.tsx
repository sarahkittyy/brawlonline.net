import ArrowDropDownRoundedIcon from "@mui/icons-material/ArrowDropDownRounded";
import Button from "@mui/material/Button";
import ButtonBase from "@mui/material/ButtonBase";
import { clsx } from "clsx";
import React, { useRef } from "react";

import styles from "./split_button.module.css";

/** A second menu part, after the label. */
export type SplitButtonEndMenu = {
  /** Its accessible name. */
  label: string;
  content?: React.ReactNode;
  onMenu: (anchor: HTMLElement) => void;
  open: boolean;
  disabled?: boolean;
  testId?: string;
};

export type SplitButtonProps = {
  variant: "contained" | "outlined";
  /** The button's own label, and what is drawn before it (an icon, a game's picture). */
  label: React.ReactNode;
  startIcon?: React.ReactNode;
  onClick: () => void;
  disabled?: boolean;
  /** The menu part: its accessible name, and where it sits ("end": an arrow after the label; "start": before it). */
  menuLabel: string;
  menuSide?: "start" | "end";
  /** What the menu part shows (default: the arrow alone). */
  menuContent?: React.ReactNode;
  /** The menu part was clicked: open the menu under the whole button (the anchor). */
  onMenu: (anchor: HTMLElement) => void;
  menuDisabled?: boolean;
  menuOpen?: boolean;
  /** With `menuSide` "start": another menu, after the label (Create room: which game before it, who can join after). */
  endMenu?: SplitButtonEndMenu;
  className?: string;
  testId?: string;
  menuTestId?: string;
};

/**
 * One button with two parts (board card, 2026-12-08): the button's action, and beside it a part that opens a menu
 * (which game it is for). One frame round both, a thin line between them, so it reads as one button with a pick,
 * not two buttons.
 */
export const SplitButton = ({
  variant,
  label,
  startIcon,
  onClick,
  disabled = false,
  menuLabel,
  menuSide = "end",
  menuContent,
  onMenu,
  menuDisabled = false,
  menuOpen = false,
  endMenu,
  className,
  testId,
  menuTestId,
}: SplitButtonProps) => {
  const ref = useRef<HTMLDivElement>(null);
  const menuPart = (
    <ButtonBase
      className={clsx(
        styles.part,
        styles.menuPart,
        menuSide === "start" ? styles.menuStart : menuContent ? styles.menuEndContent : styles.menuEnd,
      )}
      aria-label={menuLabel}
      aria-haspopup="menu"
      aria-expanded={menuOpen}
      disabled={menuDisabled}
      onClick={() => ref.current && onMenu(ref.current)}
      data-testid={menuTestId}
    >
      {menuContent}
      <ArrowDropDownRoundedIcon className={styles.arrow} />
    </ButtonBase>
  );
  const secondPart = menuSide === "start" && endMenu && (
    <>
      <span className={styles.line} aria-hidden={true} />
      <ButtonBase
        className={clsx(styles.part, styles.menuPart, endMenu.content ? styles.menuEndContent : styles.menuEnd)}
        aria-label={endMenu.label}
        aria-haspopup="menu"
        aria-expanded={endMenu.open}
        disabled={endMenu.disabled}
        onClick={() => ref.current && endMenu.onMenu(ref.current)}
        data-testid={endMenu.testId}
      >
        {endMenu.content}
        <ArrowDropDownRoundedIcon className={styles.arrow} />
      </ButtonBase>
    </>
  );
  return (
    <Button
      ref={ref}
      component="div"
      role="group"
      tabIndex={-1}
      disableRipple={true}
      disableElevation={true}
      variant={variant}
      color={variant === "outlined" ? "inherit" : "primary"}
      className={clsx(styles.split, variant === "contained" ? styles.contained : styles.outlined, className)}
    >
      {menuSide === "start" && menuPart}
      {menuSide === "start" && <span className={styles.line} aria-hidden={true} />}
      <ButtonBase className={clsx(styles.part, styles.main)} disabled={disabled} onClick={onClick} data-testid={testId}>
        {startIcon && <span className={styles.icon}>{startIcon}</span>}
        {label}
      </ButtonBase>
      {menuSide === "end" && <span className={styles.line} aria-hidden={true} />}
      {menuSide === "end" && menuPart}
      {secondPart}
    </Button>
  );
};
