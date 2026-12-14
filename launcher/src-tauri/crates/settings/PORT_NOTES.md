# ppo-settings: `src/settings`

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `settings/types.ts` | `types.rs` | no test file | - |
| `settings/default_settings.ts` | `default_settings.rs` | no test file | `default_settings.json`: 7 (the replay folder's default with the product's folder, an earlier name's, both, neither, no Documents folder) |

## What is left

`settings_manager.ts` (the Settings file, the manager), `ipc.ts`, `setup.ts`.

## How other crates use this

The settings' shape is `ppo_settings::types`: `AppSettings { accounts, settings: SettingsSchema, .. }`,
fields in snake_case, serde names the TypeScript's. Numbers are `f64` (JavaScript's number).
`default_settings::default_app_settings(&AppInfo)` is `defaultAppSettings`.
