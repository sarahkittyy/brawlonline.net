import { CooldownNoticeDialogView } from "./cooldown_notice_dialog_view";

export default {
  title: "lib/CooldownNotice",
};

const noop = () => undefined;

/** After a Ranked cooldown for desyncs (card 1012). */
export const DesyncCooldown = () => <CooldownNoticeDialogView open={true} onSubmitBugReport={noop} onClose={noop} />;
