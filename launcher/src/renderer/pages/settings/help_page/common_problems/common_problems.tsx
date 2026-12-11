import { ExternalLink as A } from "@/components/external_link";

import { SettingBlock, SettingGroup } from "../../settings_kit";
import { CommonProblemsMessages as Messages } from "./common_problems.messages";
import styles from "./common_problems.module.css";

// Microsoft's permanent link to the latest Visual C++ Redistributable (2015 and newer, x64).
const VC_REDIST_URL = "https://aka.ms/vc14/vc_redist.x64.exe";

// The problems an error message sends the player here for (handle_dolphin_exit_code.ts).
export const CommonProblems = () => {
  return (
    <SettingGroup title={Messages.commonProblems()} whole={true}>
      <SettingBlock className={styles.problem}>
        <h3>{Messages.dllsMissing()}</h3>
        <p>
          {Messages.installRedist()}{" "}
          <A className={styles.link} href={VC_REDIST_URL}>
            vc_redist.x64.exe
          </A>
        </p>
        <p>{Messages.windowsN()}</p>
        <p>{Messages.antivirus()}</p>
      </SettingBlock>
    </SettingGroup>
  );
};
