import { useMemo } from "react";

import styles from "./description.module.css";
import { descriptionBlocks } from "./description_blocks";

/** What a mod's author wrote about it. Text and lists only: their pictures, links and colours stay on the mod's page. */
export const Description = ({ html }: { html: string }) => {
  const blocks = useMemo(() => descriptionBlocks(html), [html]);
  if (blocks.length === 0) {
    return null;
  }
  return (
    <div className={styles.description} data-testid="skin-description">
      {blocks.map((block, i) =>
        typeof block === "string" ? (
          <p key={i}>{block}</p>
        ) : (
          <ul key={i}>
            {block.map((item, j) => (
              <li key={j}>{item}</li>
            ))}
          </ul>
        ),
      )}
    </div>
  );
};
