/* eslint-disable */
// Accounts with nobody signed in, against local staging (never production: check getServiceUrls'
// answer first). Only reads: no login (the staging server limits logins per network), no sign-up.
(async () => {
  const a = window.electron.accounts;
  const thrown = async (f) => {
    try {
      return { value: await f() };
    } catch (x) {
      return { threw: String(x && x.message), name: x && x.name, keys: x ? Object.keys(x) : [] };
    }
  };
  const out = { __ignore: [] };
  out.serviceUrls = await thrown(() => a.getServiceUrls());
  const urls = JSON.stringify(out.serviceUrls);
  if (!/127\.0\.0\.1/.test(urls) || /brawlonline\.|pplusonline\./i.test(urls)) {
    return { refused: "not local staging", urls };
  }
  const nobody = "00000000-0000-4000-8000-000000000000";
  out.hasSession = await thrown(() => a.hasSession(nobody));
  out.me = await thrown(() => a.me(nobody));
  out.rooms = await thrown(() => a.rooms(nobody));
  out.cooldownNotice = await thrown(() => a.cooldownNotice(nobody));
  out.searchStatus = await thrown(() => a.searchStatus(nobody));
  out.rememberedRuleset = await thrown(() => a.rememberedRuleset(nobody));
  out.publicUser = await thrown(() => a.publicUser(nobody));
  out.profileUnknown = await thrown(() => a.profile(nobody));
  out.launcherSettings = await thrown(() => a.launcherSettings());
  out.rulesetUnknown = await thrown(() => a.ruleset("ZZZZZZ"));
  out.latestChangelog = await thrown(() => a.latestChangelog());
  out.changelogs = await thrown(() => a.changelogs({}));
  out.leaderboard = await thrown(() => a.leaderboard({}));
  out.browseRulesets = await thrown(() => a.browseRulesets({}));
  out.logoutNobody = await thrown(() => a.logout(nobody));
  return out;
})()
