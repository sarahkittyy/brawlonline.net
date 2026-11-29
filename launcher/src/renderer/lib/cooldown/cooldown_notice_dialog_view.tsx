// The popup after a Ranked cooldown for desyncs (Sarah's board, card 1012, 2026-11-29): her text, a
// big filled "Submit bug report" button with the bug icon on its left, an X in the top right corner
// and, bottom left, the Discord icon linking to the Brawl Online Discord ("Ask @sarahkittyy for
// help."). It stays until the player sends a bug report or presses the X: a click beside it or Esc
// does not close it.
import { DISCORD_INVITE_URL } from "@common/product";
import BugReportOutlinedIcon from "@mui/icons-material/BugReportOutlined";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogContent from "@mui/material/DialogContent";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import Typography from "@mui/material/Typography";

import { DiscordIcon } from "@/components/discord_icon";

import { CooldownMessages as Messages } from "./cooldown.messages";

export type CooldownNoticeDialogViewProps = {
  open: boolean;
  onSubmitBugReport: () => void;
  onClose: () => void;
};

export const CooldownNoticeDialogView = ({ open, onSubmitBugReport, onClose }: CooldownNoticeDialogViewProps) => (
  <Dialog
    open={open}
    disableEscapeKeyDown={true}
    fullWidth={true}
    PaperProps={{ style: { maxWidth: 480, overflow: "hidden" } }}
  >
    <IconButton
      aria-label={Messages.close()}
      onClick={onClose}
      size="small"
      style={{ position: "absolute", right: 14, top: 12, zIndex: 1 }}
      data-testid="cooldown-close"
    >
      <CloseRoundedIcon fontSize="small" />
    </IconButton>
    <DialogContent style={{ padding: "44px 32px 8px", overflow: "visible" }}>
      <Typography style={{ fontSize: 17, lineHeight: 1.5, textAlign: "center" }} data-testid="cooldown-text">
        {Messages.desyncCooldown()}
      </Typography>
      <div style={{ display: "flex", justifyContent: "center", marginTop: 24 }}>
        <Button
          variant="contained"
          size="large"
          startIcon={<BugReportOutlinedIcon />}
          onClick={onSubmitBugReport}
          style={{ padding: "10px 28px", fontSize: 17, textTransform: "none" }}
          data-testid="cooldown-bug-report"
        >
          {Messages.submitBugReport()}
        </Button>
      </div>
    </DialogContent>
    <div style={{ display: "flex", padding: "0 12px 10px" }}>
      <Tooltip title={Messages.askForHelp()} placement="right">
        <IconButton
          component="a"
          href={DISCORD_INVITE_URL}
          target="_blank"
          rel="noopener noreferrer"
          aria-label={Messages.askForHelp()}
          data-testid="cooldown-discord"
        >
          <DiscordIcon />
        </IconButton>
      </Tooltip>
    </div>
  </Dialog>
);
