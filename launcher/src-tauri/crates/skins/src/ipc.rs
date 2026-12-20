//! The channels between the page and the Skins tab (launcher/src/skins/ipc.ts).

/// `{ kind }` → `{ count }`
pub const SKINS_SLOT_COUNT: &str = "skins_slotCount";
/// `{ req: SkinPreviewRequest }` → `{ result: { ok: true, video } | { ok: false, error } }`
pub const SKINS_PREVIEW: &str = "skins_preview";
/// `{}` → `{ state: HdTexturesState, progress: HdTexturesProgress }`
pub const SKINS_HD_STATE: &str = "skins_hdState";
/// `{}` → `{ success: true }` (the install goes on; its progress comes as SKINS_HD_PROGRESS)
pub const SKINS_HD_INSTALL: &str = "skins_hdInstall";
/// `{}` → `{ success: true }`
pub const SKINS_HD_CANCEL: &str = "skins_hdCancel";
/// `{}` → `{ success: true }`
pub const SKINS_HD_REMOVE: &str = "skins_hdRemove";
/// `{ on }` → `{ success: true }`
pub const SKINS_SET_CUSTOM_TEXTURES: &str = "skins_setCustomTextures";
/// To the page: `{ progress: HdTexturesProgress }`
pub const SKINS_HD_PROGRESS: &str = "skins_hdProgress";
