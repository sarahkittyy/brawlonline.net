import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import TextField from "@mui/material/TextField";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { MainPicture } from "@/components/main_picture/main_picture";
import { PlayerSearch } from "@/components/player_search/player_search";
import { useMainPictureUrl } from "@/components/profile/character_icon";
import { TickBox } from "@/components/tick_box/tick_box";
import { useAccount } from "@/lib/hooks/use_account";
import { useSearchText } from "@/lib/hooks/use_search_text";
import { useToasts } from "@/lib/hooks/use_toasts";
import { playSound } from "@/lib/social/sounds";
import { SettingSegmented } from "@/pages/settings/settings_kit";
import { useServices } from "@/services";
import type { AdminPlayer } from "@/services/backend/types";

import { AdminMessages as Messages } from "./admin.messages";
import styles from "./admin.module.css";
import { NoticeCard } from "./notice_card";

/** What the server takes (accounts' notices.rs MAX_CHARS). */
const MAX_CHARS = 1000;
/** Players the search suggests. */
const SUGGESTIONS = 8;

/** Who gets the notification. */
type To = "all" | "one" | "me";
type Draft = { text: string; sound: boolean; to: To; player: AdminPlayer | null };
const EMPTY: Draft = { text: "", sound: false, to: "all", player: null };

/**
 * The sidebar's Admin entry (an admin account only): writes a notification to every launcher, one player's or only
 * this account's, shows it as they will see it (and plays its sound), and only then sends it. One sent to this account
 * stays written here, to send it to the others next.
 */
export const AdminDialog = ({ open, onClose }: { open: boolean; onClose: () => void }) => {
  const [draft, setDraft] = useState(EMPTY);
  return (
    <Dialog open={open} onClose={onClose} maxWidth="sm" fullWidth={true}>
      <NotifyForm draft={draft} setDraft={setDraft} onClose={onClose} />
    </Dialog>
  );
};

/** One player, found by name or code among every account. */
const PlayerPicker = ({
  player,
  onChange,
}: {
  player: AdminPlayer | null;
  onChange: (player: AdminPlayer | null) => void;
}) => {
  const { backendService } = useServices();
  const [text, setText] = useState("");
  const search = useSearchText(text);
  const { data, isFetching } = useQuery({
    queryKey: ["adminPlayers", search],
    queryFn: () => backendService.adminPlayers(search || undefined),
    enabled: player == null,
    staleTime: 30_000,
  });
  return (
    <PlayerSearch
      value={player ? [player] : []}
      onChange={(players) => onChange(players[0] ?? null)}
      options={(data ?? []).slice(0, SUGGESTIONS)}
      loading={isFetching}
      text={text}
      onTextChange={setText}
      getKey={(p) => p.uid}
      getCode={(p) => p.connectCode}
      getName={(p) => p.displayName}
      renderPicture={(p) => <PlayerPicture main={p.main} />}
      placeholder={Messages.findPlayer()}
      max={1}
      testId="admin-notice-player"
    />
  );
};

const PlayerPicture = ({ main }: { main?: string }) => (
  <MainPicture url={useMainPictureUrl(main, undefined) ?? null} size={22} />
);

const NotifyForm = ({
  draft,
  setDraft,
  onClose,
}: {
  draft: Draft;
  setDraft: (draft: Draft) => void;
  onClose: () => void;
}) => {
  const { showSuccess } = useToasts();
  const ownUid = useAccount((s) => s.user?.uid);
  const { text, sound, to, player } = draft;
  const [previewing, setPreviewing] = useState(false);
  const [sending, setSending] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const message = text.trim();
  const toUid = to === "me" ? ownUid : to === "one" ? player?.uid : undefined;

  const preview = () => {
    setRefused(null);
    setPreviewing(true);
    if (sound) {
      playSound("invite", { preview: true });
    }
  };
  const send = async () => {
    // Never everyone's for want of the one player.
    if (to !== "all" && !toUid) {
      return;
    }
    setSending(true);
    setRefused(null);
    const result = await window.launcher.social
      .sendNotice(message, sound, toUid)
      .catch((err) => ({ ok: false as const, message: String(err) }));
    setSending(false);
    if (!result.ok) {
      setRefused(result.message);
      return;
    }
    showSuccess(Messages.sent());
    if (to !== "me") {
      setDraft(EMPTY);
    }
    onClose();
  };
  const sendLabel =
    to === "me" ? Messages.sendToMe() : to === "one" ? Messages.sendToOne(player?.displayName ?? "") : Messages.send();

  return (
    <>
      <DialogTitle>{Messages.notifyTitle()}</DialogTitle>
      <DialogContent>
        {previewing ? (
          <div className={styles.preview}>
            <NoticeCard text={message} />
          </div>
        ) : (
          <div className={styles.fields}>
            <div className={styles.to}>
              {Messages.notifyTo()}
              <SettingSegmented<To>
                aria-label={Messages.notifyTo()}
                value={to}
                onChange={(next) => setDraft({ ...draft, to: next })}
                options={[
                  { value: "all", label: Messages.toAll(), testId: "admin-notice-to-all" },
                  { value: "one", label: Messages.toOne(), testId: "admin-notice-to-one" },
                  { value: "me", label: Messages.toMe(), testId: "admin-notice-to-me" },
                ]}
              />
            </div>
            {to === "one" && (
              <div className={styles.player}>
                <PlayerPicker player={player} onChange={(p) => setDraft({ ...draft, player: p })} />
              </div>
            )}
            <TextField
              label={Messages.notifyText()}
              value={text}
              autoFocus={true}
              multiline={true}
              minRows={3}
              maxRows={12}
              fullWidth={true}
              required={true}
              inputProps={{ maxLength: MAX_CHARS, "data-testid": "admin-notice-text" }}
              onChange={(e) => setDraft({ ...draft, text: e.target.value })}
            />
            <button
              type="button"
              role="checkbox"
              aria-checked={sound}
              className={styles.soundRow}
              onClick={() => setDraft({ ...draft, sound: !sound })}
            >
              <TickBox ticked={sound} />
              {Messages.notifySound()}
            </button>
          </div>
        )}
        {refused && <p className={styles.refused}>{refused}</p>}
      </DialogContent>
      <DialogActions>
        <Button color="secondary" disabled={sending} onClick={previewing ? () => setPreviewing(false) : onClose}>
          {previewing ? Messages.back() : Messages.cancel()}
        </Button>
        {previewing ? (
          <Button variant="contained" disabled={sending} data-testid="admin-notice-send" onClick={() => void send()}>
            {sendLabel}
          </Button>
        ) : (
          <Button
            variant="contained"
            disabled={!message || (to !== "all" && !toUid)}
            data-testid="admin-notice-preview"
            onClick={preview}
          >
            {Messages.preview()}
          </Button>
        )}
      </DialogActions>
    </>
  );
};
