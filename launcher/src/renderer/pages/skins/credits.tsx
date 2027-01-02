import Popover from "@mui/material/Popover";
import Tooltip from "@mui/material/Tooltip";
import type { CreditGroup } from "@skins/types";
import { useRef, useState } from "react";

import { ExternalLink } from "@/components/external_link";

import styles from "./credits.module.css";
import { SkinsPageMessages as Messages } from "./skins_page.messages";

/**
 * "Credits" beside a mod's author: everyone the mod credits floats under it while the pointer is on it, and stays
 * while the pointer moves onto the list, whose names open their pages. Pressed (a click, the keyboard, controller
 * mode, whose ring can't go into a tooltip), the same list stays open until it is closed.
 */
export const Credits = ({ groups }: { groups: CreditGroup[] }) => {
  const button = useRef<HTMLButtonElement>(null);
  const [hovered, setHovered] = useState(false);
  const [pressed, setPressed] = useState(false);
  return (
    <>
      <Tooltip
        open={hovered && !pressed}
        onOpen={() => setHovered(true)}
        onClose={() => setHovered(false)}
        title={<CreditsList groups={groups} />}
        // (The word names the button, not the whole list.)
        describeChild={true}
        disableInteractive={false}
        disableFocusListener={true}
        arrow={false}
        enterDelay={100}
        // Forgives a pointer that cuts the corner on its way to the list.
        leaveDelay={150}
        placement="bottom-start"
        slotProps={{
          tooltip: { className: styles.tooltip },
          // (Where the pressed one is: pushed in from the window's edge, not turned to the word's other side.)
          popper: { modifiers: [{ name: "flip", options: { flipVariations: false } }] },
        }}
      >
        <button
          ref={button}
          type="button"
          className={styles.open}
          aria-haspopup="dialog"
          onClick={() => {
            setHovered(false);
            setPressed(true);
          }}
        >
          {Messages.credits()}
        </button>
      </Tooltip>
      <Popover
        open={pressed}
        anchorEl={button.current}
        onClose={() => setPressed(false)}
        anchorOrigin={{ vertical: "bottom", horizontal: "left" }}
        slotProps={{ paper: { className: styles.popover, role: "dialog", "aria-label": Messages.credits() } }}
      >
        <CreditsList groups={groups} />
      </Popover>
    </>
  );
};

const CreditsList = ({ groups }: { groups: CreditGroup[] }) => (
  <div className={styles.list} data-testid="mod-credits">
    {groups.map((group, i) => (
      <section key={i}>
        {group.name && <h3>{group.name}</h3>}
        {group.people.map((person, j) => (
          <div key={j} className={styles.person}>
            {person.page ? (
              <ExternalLink href={person.page} title={Messages.openInBrowser()}>
                {person.name}
              </ExternalLink>
            ) : (
              <span>{person.name}</span>
            )}
            {person.role && <small>{person.role}</small>}
          </div>
        ))}
      </section>
    ))}
  </div>
);
