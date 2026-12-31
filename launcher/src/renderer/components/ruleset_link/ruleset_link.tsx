import { BASE_DOMAIN } from "@common/product";
import { splitRulesetLinks } from "@common/ruleset_links";
import RuleOutlinedIcon from "@mui/icons-material/RuleOutlined";
import { useQuery } from "@tanstack/react-query";
import React from "react";

import { useOpenRuleset } from "@/lib/rulesets/open_ruleset";
import { rulesetTitle } from "@/lib/rulesets/use_remembered_ruleset";
import { useServices } from "@/services";

import styles from "./ruleset_link.module.css";

/**
 * A link to a ruleset (brawlonline.net/r/<code>) in a chat line or a notification: its name, in the text's own font
 * and underlined as the other links are; a click opens it on the Rulesets page. The link itself until the name is
 * known, plain text when no ruleset has the code. A published version never changes, so it is looked up once.
 */
export const RulesetLink = ({ code, text }: { code: string; text: string }) => {
  const { backendService } = useServices();
  const openRuleset = useOpenRuleset();
  const { data, error } = useQuery({
    queryKey: ["ruleset", code],
    queryFn: () => backendService.fetchRuleset(code),
    staleTime: Infinity,
    retry: false,
    retryOnMount: false,
    refetchOnWindowFocus: false,
  });
  if ((error as { status?: number } | null)?.status === 404) {
    return <>{text}</>;
  }
  return (
    <a
      className={styles.link}
      href={`https://${BASE_DOMAIN}/r/${code}`}
      title={data ? rulesetTitle(data) : undefined}
      data-testid="ruleset-link"
      onClick={(e) => {
        e.preventDefault();
        // A drag that selected text across the link isn't a click on it.
        if (window.getSelection()?.isCollapsed !== false) {
          openRuleset(code);
        }
      }}
    >
      <RuleOutlinedIcon className={styles.icon} />
      {data ? `${data.ruleset.name} v${data.ruleset.version}` : text}
    </a>
  );
};

/** A text with its ruleset links as RulesetLinks; `renderPlain` draws what is between them (default: as it is). */
export const WithRulesetLinks = ({
  text,
  renderPlain = (t) => t,
}: {
  text: string;
  renderPlain?: (text: string) => React.ReactNode;
}) => (
  <>
    {splitRulesetLinks(text).map((s, i) =>
      s.code ? (
        <RulesetLink key={i} code={s.code} text={s.text} />
      ) : (
        <React.Fragment key={i}>{renderPlain(s.text)}</React.Fragment>
      ),
    )}
  </>
);
