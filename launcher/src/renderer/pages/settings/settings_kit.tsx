// What every setting is made of: a titled group is one outlined panel of rows, and a
// row has its name and description at the left and its control at the right (under the text where the two don't fit
// side by side). One switch, one button, one path box, one segmented choice and one slider, so no two settings look
// different for no reason. The page's search hides the rows that don't have its words (settings_page.tsx).
import { css } from "@emotion/react";
import CircularProgress from "@mui/material/CircularProgress";
import LinearProgress from "@mui/material/LinearProgress";
import type { SliderProps } from "@mui/material/Slider";
import Slider from "@mui/material/Slider";
import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import type { OpenDialogOptions } from "electron";
import React from "react";

import { PathInputMessages } from "@/components/path_input/path_input.messages";

import styles from "./settings_kit.module.css";

/**
 * The search: the words typed (lower case, "" for none), and whether everything under here shows anyway (its group's
 * or its section's name has them).
 */
export const SettingsSearchContext = React.createContext<{ query: string; showAll: boolean }>({
  query: "",
  showAll: false,
});

/** Inside a row: its parts show and hide with it, not each by itself. */
const InsideRowContext = React.createContext(false);

/** The launcher's dropdown (components/form/dropdown) and MUI's switch in a row's control, at the rows' size. */
const controlLook = css`
  .MuiOutlinedInput-root {
    max-width: 100%;
  }
  .MuiOutlinedInput-root .MuiOutlinedInput-notchedOutline {
    border-width: 1px;
    border-radius: 8px;
    border-color: var(--line);
  }
  .MuiOutlinedInput-root .MuiSelect-outlined {
    min-height: 0;
    padding: 0 32px 0 11px;
    font-size: 13px;
    line-height: 28px;
  }
  .MuiSwitch-root {
    flex: none;
  }
`;

export const searchMatches = (text: string | null | undefined, query: string) =>
  (text ?? "").toLowerCase().includes(query);

/** Whether the search hides this part: it shows while nothing is typed, or its text has the words. */
const useHiddenBySearch = (ref: React.RefObject<HTMLElement>, skip: boolean) => {
  const { query, showAll } = React.useContext(SettingsSearchContext);
  const [hidden, setHidden] = React.useState(false);
  React.useLayoutEffect(() => {
    setHidden(!skip && !showAll && query !== "" && !searchMatches(ref.current?.textContent, query));
  }, [ref, skip, showAll, query]);
  return hidden;
};

type SettingGroupProps = {
  /** The group's name, over its panel. */
  title?: React.ReactNode;
  /** The words of `title` for the search, where it is not a string. */
  titleText?: string;
  /** A short line after the name (a version). */
  hint?: React.ReactNode;
  /** The element's id: the page scrolls here for a link to it (settings_page.tsx). */
  id?: string;
  /** One thing (an add-on's card): the search shows all of it when any of it has the words. */
  whole?: boolean;
  className?: string;
  panelClassName?: string;
  panelRef?: React.Ref<HTMLDivElement>;
  panelProps?: React.HTMLAttributes<HTMLDivElement> & Record<`data-${string}`, string | undefined>;
  children: React.ReactNode;
};

/** A titled panel of rows. */
export const SettingGroup = ({
  title,
  titleText,
  hint,
  id,
  whole,
  className,
  panelClassName,
  panelRef,
  panelProps,
  children,
}: SettingGroupProps) => {
  const search = React.useContext(SettingsSearchContext);
  const ref = React.useRef<HTMLElement>(null);
  const name = titleText ?? (typeof title === "string" ? title : "");
  const [wholeHasWords, setWholeHasWords] = React.useState(false);
  React.useLayoutEffect(() => {
    setWholeHasWords(whole === true && search.query !== "" && searchMatches(ref.current?.textContent, search.query));
  }, [whole, search.query]);
  const showAll =
    search.showAll || wholeHasWords || (search.query !== "" && name !== "" && searchMatches(name, search.query));
  const value = React.useMemo(() => ({ query: search.query, showAll }), [search.query, showAll]);
  return (
    <section ref={ref} className={clsx(styles.group, className)} id={id} data-setting-group="">
      {title && (
        <div className={styles.groupHead} data-setting-group-title="">
          <span className={styles.groupTitle}>{title}</span>
          {hint && <span className={styles.groupHint}>{hint}</span>}
        </div>
      )}
      <div ref={panelRef} {...panelProps} className={clsx(styles.panel, panelClassName)}>
        <SettingsSearchContext.Provider value={value}>{children}</SettingsSearchContext.Provider>
      </div>
    </section>
  );
};

type SettingRowProps = {
  label: React.ReactNode;
  /** An icon before the name (an outlined Material icon, drawn bright): what the eye finds the setting by. */
  icon?: React.ReactNode;
  description?: React.ReactNode;
  /** The control, at the right. */
  children?: React.ReactNode;
  /** What belongs to the row and goes under it, the panel's whole width: rows that hang on it, a note, a bar. */
  below?: React.ReactNode;
  /** It hangs under the row above it. */
  sub?: boolean;
  /** Greyed (its control says itself that it is off). */
  disabled?: boolean;
  /** Over the control: why it can't change ("Close Dolphin to change this setting"). */
  tooltip?: string;
  /** The id of the control the name is the label of. */
  htmlFor?: string;
  testId?: string;
};

/** A setting: its name and description at the left, its control at the right. */
export const SettingRow = ({
  label,
  icon,
  description,
  children,
  below,
  sub,
  disabled,
  tooltip,
  htmlFor,
  testId,
}: SettingRowProps) => {
  const ref = React.useRef<HTMLDivElement>(null);
  const inside = React.useContext(InsideRowContext);
  const hidden = useHiddenBySearch(ref, inside);
  const line = (
    <div
      className={clsx(styles.row, sub && styles.sub, disabled && styles.off)}
      data-testid={inside ? testId : undefined}
    >
      {icon && (
        <span className={styles.icon} aria-hidden={true}>
          {icon}
        </span>
      )}
      <div className={clsx(styles.text, !description && styles.textShort)}>
        {htmlFor ? (
          <label className={styles.label} htmlFor={htmlFor}>
            {label}
          </label>
        ) : (
          <div className={styles.label}>{label}</div>
        )}
        {description && <div className={styles.description}>{description}</div>}
      </div>
      {children != null && children !== false && (
        <Tooltip title={tooltip ?? ""} placement="bottom-end">
          <div className={styles.control} css={controlLook}>
            {children}
          </div>
        </Tooltip>
      )}
    </div>
  );
  if (inside) {
    return line;
  }
  return (
    <div ref={ref} className={styles.item} data-setting-row="" hidden={hidden} data-testid={testId}>
      <InsideRowContext.Provider value={true}>
        {line}
        {below}
      </InsideRowContext.Provider>
    </div>
  );
};

type SettingToggleProps = Omit<SettingRowProps, "children" | "htmlFor"> & {
  value: boolean;
  onChange: (value: boolean) => void;
  /** Before the switch (a value, a button). */
  extra?: React.ReactNode;
  /** The switch's own id and test id (the name is its label either way). */
  id?: string;
  switchTestId?: string;
};

/** A row whose control is a switch. */
export const SettingToggle = ({ value, onChange, extra, id, switchTestId, ...row }: SettingToggleProps) => {
  const ownId = React.useId();
  const switchId = id ?? ownId;
  return (
    <SettingRow {...row} htmlFor={switchId}>
      {extra}
      <Switch
        id={switchId}
        size="small"
        color="primary"
        checked={value}
        disabled={row.disabled}
        onChange={(e) => onChange(e.target.checked)}
        data-testid={switchTestId}
      />
    </SettingRow>
  );
};

/**
 * A part too big for a row (Input Delay's tiles, Quick Chat, an add-on's facts), the panel's whole width. `stack`:
 * its parts one under the other with the same space between them.
 */
export const SettingBlock = ({
  children,
  className,
  stack,
  testId,
}: {
  children: React.ReactNode;
  className?: string;
  stack?: boolean;
  testId?: string;
}) => {
  const ref = React.useRef<HTMLDivElement>(null);
  const inside = React.useContext(InsideRowContext);
  const hidden = useHiddenBySearch(ref, inside);
  const classes = clsx(styles.block, stack && styles.stack, className);
  if (inside) {
    return (
      <div className={classes} data-testid={testId}>
        {children}
      </div>
    );
  }
  return (
    <div ref={ref} className={classes} data-setting-row="" hidden={hidden} data-testid={testId}>
      <InsideRowContext.Provider value={true}>{children}</InsideRowContext.Provider>
    </div>
  );
};

/**
 * A part with a look of its own that the search shows and hides as it does a row (a game of Mod Versions, Help's
 * boxes).
 */
export const SettingSearchItem = ({
  children,
  className,
  testId,
}: {
  children: React.ReactNode;
  className?: string;
  testId?: string;
}) => {
  const ref = React.useRef<HTMLDivElement>(null);
  const hidden = useHiddenBySearch(ref, false);
  return (
    <div ref={ref} className={className} data-setting-row="" hidden={hidden} data-testid={testId}>
      <InsideRowContext.Provider value={true}>{children}</InsideRowContext.Provider>
    </div>
  );
};

/** Names and their values, a line each (an add-on's Installed, Latest). For inside a block. */
export const SettingFacts = ({
  facts,
}: {
  facts: readonly { label: string; value: React.ReactNode; strong?: boolean; testId?: string }[];
}) => (
  <dl className={styles.facts}>
    {facts.map((fact) => (
      <React.Fragment key={fact.label}>
        <dt>{fact.label}</dt>
        <dd className={fact.strong ? styles.factStrong : undefined} data-testid={fact.testId}>
          {fact.value}
        </dd>
      </React.Fragment>
    ))}
  </dl>
);

/**
 * A panel's last line: its buttons, side by side (they wrap). `end`: the ones at the right (Remove). Nothing without
 * a button.
 */
export const SettingActions = ({ children, end }: { children?: React.ReactNode; end?: React.ReactNode }) => {
  const has = (nodes: React.ReactNode) => React.Children.toArray(nodes).length > 0;
  if (!has(children) && !has(end)) {
    return null;
  }
  return (
    <SettingBlock className={styles.actions}>
      {children}
      {has(end) && <span className={styles.actionsEnd}>{end}</span>}
    </SettingBlock>
  );
};

/** Something running: what it does, its bar and the button that stops it. */
export const SettingProgress = ({
  text,
  percent,
  cancel,
  testId,
}: {
  text?: React.ReactNode;
  /** 0-100; the bar runs without one. */
  percent?: number;
  /** The button after the bar. */
  cancel?: React.ReactNode;
  testId?: string;
}) => (
  <SettingBlock testId={testId}>
    {text != null && text !== "" && <div className={styles.progressText}>{text}</div>}
    <div className={styles.progress}>
      <LinearProgress
        className={styles.progressBar}
        variant={percent != null ? "determinate" : "indeterminate"}
        value={percent ?? 0}
      />
      {cancel}
    </div>
  </SettingBlock>
);

export const SettingNote = ({
  children,
  error,
  testId,
  className,
}: {
  children: React.ReactNode;
  error?: boolean;
  testId?: string;
  className?: string;
}) => (
  <div className={clsx(error ? styles.error : styles.note, className)} data-testid={testId}>
    {children}
  </div>
);

/** A value beside a control ("2 frames", "15%"). */
export const SettingValue = ({ children, testId }: { children: React.ReactNode; testId?: string }) => (
  <span className={styles.value} data-testid={testId}>
    {children}
  </span>
);

/** A small outlined tag after a name ("BETA"). */
export const SettingTag = ({ children }: { children: React.ReactNode }) => (
  <span className={styles.tag}>{children}</span>
);

type SettingButtonProps = Omit<React.ButtonHTMLAttributes<HTMLButtonElement>, "type"> & {
  /** "main": the row's one action that does the thing; "danger": it deletes; "quiet": no outline. */
  kind?: "main" | "danger" | "quiet";
  /** An icon and nothing else (give it an aria-label). */
  iconOnly?: boolean;
  startIcon?: React.ReactNode;
  /** A spinner after the words. */
  busy?: boolean;
  "data-testid"?: string;
};

/** Settings' one button. */
export const SettingButton = React.forwardRef<HTMLButtonElement, SettingButtonProps>(function SettingButton(
  { kind, iconOnly, startIcon, busy, className, children, ...rest },
  ref,
) {
  return (
    <button
      ref={ref}
      type="button"
      {...rest}
      className={clsx(
        styles.button,
        kind === "main" && styles.buttonMain,
        kind === "danger" && styles.buttonDanger,
        kind === "quiet" && styles.buttonQuiet,
        iconOnly && styles.buttonIcon,
        className,
      )}
    >
      {startIcon}
      {children}
      {busy && <CircularProgress size={12} thickness={6} color="inherit" />}
    </button>
  );
});

type SettingPathProps = {
  value?: string | null;
  placeholder?: string;
  onSelect: (path: string) => void;
  options?: OpenDialogOptions;
  disabled?: boolean;
  /** Over the button: why it can't change. */
  tooltip?: string;
  /** The button's words (default "Select"). */
  buttonText?: string;
  /** Inside the box, at its right (the disc's check, a folder button). */
  end?: React.ReactNode;
  /** The path is wrong: the box shows red. */
  error?: boolean;
};

/** A file or folder: its path in a box (a long one keeps its end) and the button that picks another. */
export const SettingPath = ({
  value,
  placeholder,
  onSelect,
  options,
  disabled,
  tooltip,
  buttonText,
  end,
  error,
}: SettingPathProps) => {
  const pick = async () => {
    const result = await window.electron.common.showOpenDialog({ properties: ["openFile"], ...options });
    if (result.canceled || result.filePaths.length === 0) {
      return;
    }
    onSelect(result.filePaths[0]);
  };
  return (
    <>
      <span
        className={clsx(styles.path, !value && styles.pathEmpty, error && styles.pathError)}
        title={value || undefined}
      >
        <span className={styles.pathText}>
          <bdi dir="ltr">{value || placeholder}</bdi>
        </span>
        {end && <span className={styles.pathEnd}>{end}</span>}
      </span>
      <Tooltip title={tooltip ?? ""}>
        <span>
          <SettingButton disabled={disabled} onClick={() => void pick()}>
            {buttonText ?? PathInputMessages.select()}
          </SettingButton>
        </span>
      </Tooltip>
    </>
  );
};

type SettingSegmentedProps<T> = {
  value: T;
  options: readonly { value: T; label: React.ReactNode; disabled?: boolean; testId?: string }[];
  onChange: (value: T) => void;
  disabled?: boolean;
  "aria-label"?: string;
  testId?: string;
};

/** One of a few choices, side by side. */
export function SettingSegmented<T extends string | number>({
  value,
  options,
  onChange,
  disabled,
  testId,
  ...rest
}: SettingSegmentedProps<T>) {
  return (
    <span className={styles.segmented} role="radiogroup" aria-label={rest["aria-label"]} data-testid={testId}>
      {options.map((option) => (
        <button
          key={String(option.value)}
          type="button"
          role="radio"
          aria-checked={option.value === value}
          disabled={disabled || option.disabled}
          className={clsx(styles.segment, option.value === value && styles.segmentOn)}
          onClick={() => option.value !== value && onChange(option.value)}
          data-testid={option.testId}
        >
          {option.label}
        </button>
      ))}
    </span>
  );
}

type SettingSliderProps = SliderProps & {
  /** Icons at the slider's ends. */
  left?: React.ReactNode;
  right?: React.ReactNode;
  /** The value in words, after it ("100%"). */
  text?: string;
};

/** A slider at the rows' size. */
export const SettingSlider = ({ left, right, text, ...slider }: SettingSliderProps) => (
  <>
    <span className={styles.slider}>
      {left}
      <Slider size="small" {...slider} />
      {right}
    </span>
    {text != null && <span className={clsx(styles.value, styles.sliderValue)}>{text}</span>}
  </>
);
