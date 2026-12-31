export const RulesetBoxMessages = {
  label: () => "Ruleset code",
  placeholder: () => "Ruleset code",
  tooltip: () => 'Ruleset code to use for all created rooms. Find codes at the top -> "Rulesets"',
  // `game`: "P+", or the mod the client is switched to ("Cobalt 1.34"; its own rules are its rooms' default).
  defaultRules: (game: string) => "{0} default rules",
  clear: (game: string) => "Use {0} default rules",
  notACode: () => "Codes are 6 letters",
  unknownCode: () => "No ruleset has this code",
  // The ruleset button's menu (new words, for Sarah's review). `game`: the ruleset's own.
  codeOrLink: () => "Ruleset code or link",
  otherGame: (game: string) => `This ruleset is for ${game}`,
};
