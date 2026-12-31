import { useCallback } from "react";
import { useNavigate } from "react-router-dom";
import { create } from "zustand";

/** The ruleset the Rulesets page is asked to open (its code), until it takes it. */
export const useRulesetToOpen = create<{ code: string | null }>(() => ({ code: null }));

/** Goes to a ruleset on the Rulesets page. */
export const useOpenRuleset = () => {
  const navigate = useNavigate();
  return useCallback(
    (code: string) => {
      useRulesetToOpen.setState({ code });
      navigate("/main/rulesets");
    },
    [navigate],
  );
};
