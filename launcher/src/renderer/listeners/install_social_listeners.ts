import type { SocialState } from "@social/types";
import log from "electron-log";

import { useAccount } from "@/lib/hooks/use_account";
import { awayFromGame, matchAlert, matchConnected } from "@/lib/social/match_alert";
import { installSavedTabs } from "@/lib/social/saved_tabs";
import { playSound } from "@/lib/social/sounds";
import { useSocial } from "@/lib/social/use_social";

/**
 * The launcher's social connection follows the logged-in account (once online play is set up);
 * a message opens its player's tab (collapsed, flashing) and, with the bell on, a message or an
 * invite plays its sound, and so do, while the game isn't focused, a match found (once the game is connected
 * to the opponent) and a player joining the player's room (match_alert.ts). Invite answers and toasts are
 * handled by SocialRoot, which has the services' hooks. The chat tabs are remembered per account across
 * restarts (saved_tabs.ts).
 */
export function installSocialListeners() {
  const social = window.launcher.social;
  installSavedTabs();
  // The app sends the parts of the state that changed: those that come before the whole state wait for it
  // and go over it (they may be newer than it: the two come by different ways).
  let early: Partial<SocialState> | null = {};
  social.onStateChange((changes) => {
    if (early) {
      early = { ...early, ...changes };
    } else {
      useSocial.getState().applyChanges(changes);
    }
  });
  void social.getState().then((state) => {
    const changes = early ?? {};
    early = null;
    useSocial.getState().setState({ ...state, ...changes });
  });

  let connected: string | undefined;
  const follow = () => {
    const { user, userData } = useAccount.getState();
    const uid = user && userData?.playKey ? user.uid : undefined;
    if (uid === connected) {
      return;
    }
    connected = uid;
    void (uid ? social.connect(uid) : social.disconnect());
  };
  useAccount.subscribe(follow);
  follow();

  const { netplayFocused } = window.launcher.dolphin;
  let matchesFound = 0;
  const playAlert = async (sound: NonNullable<ReturnType<typeof matchAlert>>) => {
    if (sound === "match-found") {
      const match = ++matchesFound;
      const matched = () => match === matchesFound && useSocial.getState().state.queue?.state === "playing";
      if (!(await matchConnected(async () => (await netplayFocused()).searching, matched))) {
        return;
      }
    }
    if (await awayFromGame(async () => (await netplayFocused()).focused, document.hasFocus())) {
      playSound(sound);
    }
  };
  useSocial.subscribe((now, before) => {
    const sound = now.state === before.state ? null : matchAlert(before.state, now.state);
    if (sound) {
      playAlert(sound).catch(log.warn);
    }
  });

  social.onEvent((event) => {
    switch (event.type) {
      case "message": {
        const tab = useSocial.getState().tabs.find((t) => t.uid === event.uid);
        useSocial.getState().openTab(event.uid, false);
        if (!tab?.open || !document.hasFocus()) {
          playSound("chat-message");
        }
        break;
      }
      case "invite":
      case "friend-request":
        playSound("invite");
        break;
      case "notice":
        if (event.sound) {
          playSound("invite");
        }
        break;
    }
  });
}
