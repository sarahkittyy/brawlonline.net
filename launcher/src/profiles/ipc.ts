import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type {
  ExportAbout,
  ImportedProfile,
  ProfileParts,
  ProfileProgress,
  ProfilesChanged,
  ProfilesState,
  SharedProfile,
} from "./types";

// ppo-profiles setup.rs

export const ipc_profilesState = makeEndpoint.main("profiles_state", <EmptyPayload>_, <ProfilesState>_);

export const ipc_profilesCreate = makeEndpoint.main("profiles_create", <{ from?: string }>_, <ProfilesChanged>_);

export const ipc_profilesSwitch = makeEndpoint.main("profiles_switch", <{ id: string }>_, <ProfilesChanged>_);

export const ipc_profilesRename = makeEndpoint.main(
  "profiles_rename",
  <{ id: string; name: string }>_,
  <ProfilesChanged>_,
);

export const ipc_profilesRemove = makeEndpoint.main("profiles_remove", <{ id: string }>_, <ProfilesChanged>_);

export const ipc_profilesExportAbout = makeEndpoint.main("profiles_exportAbout", <{ id: string }>_, <ExportAbout>_);

export const ipc_profilesExport = makeEndpoint.main(
  "profiles_export",
  <{ id: string; parts: ProfileParts; files: boolean }>_,
  <{ path: string | null }>_,
);

export const ipc_profilesLook = makeEndpoint.main(
  "profiles_look",
  <{ path: string }>_,
  <{ profile: SharedProfile | null }>_,
);

export const ipc_profilesImport = makeEndpoint.main(
  "profiles_import",
  <{ path: string; parts: ProfileParts; name?: string }>_,
  <{ imported: ImportedProfile | null }>_,
);

export const ipc_profilesCancel = makeEndpoint.main("profiles_cancel", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_profilesProgressEvent = makeEndpoint.renderer("profiles_progress", <ProfileProgress>_);
