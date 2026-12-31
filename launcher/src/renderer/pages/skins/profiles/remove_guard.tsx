import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";

import { ProfilesMessages as Messages } from "./profiles.messages";
import { useProfiles } from "./profiles_store";

/** Asks before something goes that another profile has on (`mayRemove`). */
export const RemoveGuard = () => {
  const asking = useProfiles((s) => s.asking);
  return (
    <ConfirmationModal
      open={asking !== null}
      title={Messages.alsoOn(asking?.names ?? [])}
      confirmText={Messages.remove()}
      closeOnSubmit={false}
      onClose={() => asking?.answer(false)}
      onSubmit={() => asking?.answer(true)}
    >
      {Messages.removeAnyway()}
    </ConfirmationModal>
  );
};
