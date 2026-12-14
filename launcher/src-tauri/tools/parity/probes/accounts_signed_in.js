/* eslint-disable */
// Accounts signed in to a local staging test account (tools/staging/staging.py's "Red"; never a
// real account, never production: getServiceUrls is checked first). Logs in, reads, logs out.
(async () => {
  const a = window.electron.accounts;
  const thrown = async (f) => {
    try {
      return { value: await f() };
    } catch (x) {
      return { threw: String(x && x.message), name: x && x.name, keys: x ? Object.keys(x) : [] };
    }
  };
  const urls = JSON.stringify(await a.getServiceUrls());
  if (!/127\.0\.0\.1/.test(urls) || /brawlonline\.|pplusonline\./i.test(urls)) {
    return { refused: "not local staging", urls };
  }
  // Values that change between the two launchers' logins or with the time.
  const out = { __ignore: ["login.value.lastLoginAt", "me.value.lastLoginAt", "searchStatus.value.serverTime"] };
  // The server limits logins per address: waited out as it says (both launchers log in here).
  for (let tries = 0; tries < 4; tries++) {
    out.login = await thrown(() => a.login("staging-red@staging.test", "staging-pass"));
    const wait = /Try again in (\d+) s/.exec(out.login.threw || "");
    if (!wait) {
      break;
    }
    await new Promise((r) => setTimeout(r, (Number(wait[1]) + 1) * 1000));
  }
  const uid = out.login.value && out.login.value.uid;
  if (!uid) {
    window.__accountsProbe = out;
    return out;
  }
  out.hasSession = await thrown(() => a.hasSession(uid));
  out.me = await thrown(() => a.me(uid));
  out.publicUser = await thrown(() => a.publicUser(uid));
  out.profile = await thrown(() => a.profile(uid));
  out.rooms = await thrown(() => a.rooms(uid));
  out.cooldownNotice = await thrown(() => a.cooldownNotice(uid));
  out.searchStatus = await thrown(() => a.searchStatus(uid));
  out.rememberedRuleset = await thrown(() => a.rememberedRuleset(uid));
  out.myRulesets = await thrown(() => a.myRulesets(uid));
  out.recentRulesets = await thrown(() => a.recentRulesets(uid));
  out.matchHistory = await thrown(() => a.matchHistory(uid, {}));
  out.friendsLeaderboard = await thrown(() => a.friendsLeaderboard(uid));
  out.opponents = await thrown(() => a.opponents(uid, ""));
  out.twitchStreams = await thrown(() => a.twitchStreams(uid));
  out.adminPlayers = await thrown(() => a.adminPlayers(uid, ""));
  out.logout = await thrown(() => a.logout(uid));
  out.hasSessionAfter = await thrown(() => a.hasSession(uid));
  out.meAfter = await thrown(() => a.me(uid));
  // Kept for a look afterwards (`eval ... window.__accountsProbe`): another run is another login.
  window.__accountsProbe = out;
  return out;
})()
