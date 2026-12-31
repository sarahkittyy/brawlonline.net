import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import TextField from "@mui/material/TextField";
import { useState } from "react";

import { TickBox } from "@/components/tick_box/tick_box";
import { useToasts } from "@/lib/hooks/use_toasts";
import { playSound } from "@/lib/social/sounds";

import { AdminMessages as Messages } from "./admin.messages";
import styles from "./admin.module.css";
import { NoticeCard } from "./notice_card";

/** What the server takes (accounts' notices.rs MAX_CHARS). */
const MAX_CHARS = 1000;

/**
 * The sidebar's Admin entry (an admin account only): writes a notification to every launcher, shows it as they will
 * see it (and plays its sound), and only then sends it.
 */
export const AdminDialog = ({ open, onClose }: { open: boolean; onClose: () => void }) => (
  <Dialog open={open} onClose={onClose} maxWidth="sm" fullWidth={true}>
    <NotifyForm onClose={onClose} />
  </Dialog>
);

const NotifyForm = ({ onClose }: { onClose: () => void }) => {
  const { showSuccess } = useToasts();
  const [text, setText] = useState("");
  const [sound, setSound] = useState(false);
  const [previewing, setPreviewing] = useState(false);
  const [sending, setSending] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const message = text.trim();

  const preview = () => {
    setRefused(null);
    setPreviewing(true);
    if (sound) {
      playSound("invite", { preview: true });
    }
  };
  const send = async () => {
    setSending(true);
    setRefused(null);
    const result = await window.launcher.social
      .sendNotice(message, sound)
      .catch((err) => ({ ok: false as const, message: String(err) }));
    setSending(false);
    if (!result.ok) {
      setRefused(result.message);
      return;
    }
    showSuccess(Messages.sent());
    onClose();
  };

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
              onChange={(e) => setText(e.target.value)}
            />
            <button
              type="button"
              role="checkbox"
              aria-checked={sound}
              className={styles.soundRow}
              onClick={() => setSound(!sound)}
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
            {Messages.send()}
          </Button>
        ) : (
          <Button variant="contained" disabled={!message} data-testid="admin-notice-preview" onClick={preview}>
            {Messages.preview()}
          </Button>
        )}
      </DialogActions>
    </>
  );
};
