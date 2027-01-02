import type { ListingItem } from "@skins/types";
import { useCallback, useEffect, useState } from "react";

import { useIsAdmin } from "@/lib/hooks/use_account";
import { errorText } from "@/pages/skins/refusal";

import { OwnModTools } from "./own_mod_tools";
import styles from "./own_mods.module.css";
import { loadOwnMods, ownNumber, useOwnMods } from "./own_mods_store";

/** An admin's tools on the page of one of our own mods; nothing for anyone else, or on another site's mod. */
export const OwnModAdmin = ({ item, onDeleted }: { item: ListingItem; onDeleted: () => void }) => {
  const isAdmin = useIsAdmin();
  const id = ownNumber(item.id);
  const mod = useOwnMods((s) => s.mods?.find((m) => m.id === id));
  const [error, setError] = useState("");
  const failed = useCallback((e: Error) => setError(errorText(e)), []);
  const mine = isAdmin && id !== null;
  useEffect(() => {
    if (mine) {
      loadOwnMods().catch(failed);
    }
  }, [mine, failed]);
  if (!mine) {
    return null;
  }
  return (
    <div>
      {mod && <OwnModTools mod={mod} onError={failed} onDeleted={onDeleted} />}
      {error && <p className={styles.error}>{error}</p>}
    </div>
  );
};
