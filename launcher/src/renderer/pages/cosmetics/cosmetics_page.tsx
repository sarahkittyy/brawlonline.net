import { useState } from "react";

import { Tabs } from "@/pages/home/tabs/tabs";
import { MusicPage } from "@/pages/music/music_page";
import { SkinsPage } from "@/pages/skins/skins_page";

import { CosmeticsMessages as Messages } from "./cosmetics_page.messages";
import styles from "./cosmetics_page.module.css";

/** Skins and Music: what only this player's own game shows and plays. */
type Tab = "skins" | "music";

const TAB_KEY = "cosmetics-tab";

export const CosmeticsPage = () => {
  const [tab, setTab] = useState<Tab>(() => (localStorage.getItem(TAB_KEY) === "music" ? "music" : "skins"));
  const tabs = (
    <Tabs
      value={tab}
      onChange={(id) => {
        localStorage.setItem(TAB_KEY, id);
        setTab(id as Tab);
      }}
      tabs={[
        { id: "skins", label: Messages.skins() },
        { id: "music", label: Messages.music() },
      ]}
    />
  );
  return tab === "music" ? (
    <MusicPage lead={tabs} />
  ) : (
    <div className={styles.skins}>
      <div className={styles.bar}>{tabs}</div>
      <SkinsPage />
    </div>
  );
};
