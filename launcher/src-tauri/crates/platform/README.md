# ppo-platform

Who and where the launcher is, main.log, and the start-up steps before the modules are installed.
Plain Rust: no Tauri dependency.

## The start

`startup::start` does steps 1 to 6 in one call, first thing in `main()`, before any other thread
exists (it sets environment variables):

```rust
let (prepared, log) = ppo_platform::startup::start(
    &StartInput {
        identity: AppIdentity {
            packaged,                  // an installed launcher
            version,                   // the build's version
            resources: None,           // Some(folder) where the resources are, else beside the exe
        },
        argv: std::env::args().collect(),
        node_env_development: false,   // NODE_ENV === "development"; a release build is "production"
        debug_prod: false,             // DEBUG_PROD === "true"
    },
    true,                              // write main.log
)?;                                    // Err: a PPO_* test switch has a bad value: the launcher does not start
```

1. The name: `Brawl Online`, `Brawl Online-dev` when not packaged (`prepared.app.name`), and on
   Windows the AppUserModelID (`product::APP_ID`).
2. `GTK_IM_MODULE=gtk-im-context-simple` on SteamOS and in gamescope (`prepared.gtk_input_method`).
3. A staging build's `<resources>/staging-env.json`: its `PPO_*` text values become environment
   variables, unless the variable is already set (`prepared.staging_env`).
4. Test mode (`prepared.test_mode`): with `PPO_USER_DATA_DIR`, userData is that folder and the logs
   are `<that folder>/logs`; both are made.
5. Otherwise the userData folder is made and the legacy folder check runs
   (`prepared.legacy_user_data`). The folder is made first, so the check always finds it and
   leaves a profile under the old name `PlusOnline` where it is.
6. The log is installed (`ppo_core::log::set_sink`): main.log's level is info in development and
   test mode, else warn; the console gets every line. A panic is logged as `Unhandled Error: ...`.

Then the app:

7. The single instance lock.
8. `prepared.flags` goes to the modules.
9. `prepared.remote_debugging_port` (test mode's port, else 9222 in development, else none) is for
   the web view; the web view's profile folder is `prepared.app.paths.user_data`.
10. `prepared.log_start_lines()` once the modules are installed: the GTK line, the legacy folder
    line and the test mode line.
11. At `ready`, in every start: `log::preload::write(userData)`, before the modules' waits for
    `ready` go on.
12. After the app is ready: `changelog_version::note_launch_version(&settings, &prepared.app.version).await`
    (the settings manager implements `LaunchVersionSettings`), then
    `url_scheme::register_url_scheme(&RegisterOptions { packaged, test_mode: prepared.test_mode.active, exe })`
    on a thread of its own (on Linux it runs `xdg-mime`).
13. `bootstrap::get_app_bootstrap(&prepared.app, BootstrapEnv { is_development, test_mode, flags }, update_state)`
    answers the page's bootstrap request. `is_development` there is `NODE_ENV !== "production"`,
    which is not `prepared.is_development`.
14. The page's log: a `send` on `log::renderer::CHANNEL` goes to `log.renderer_message(&value)` (the
    value as the bridge's codec encodes it); on `Outcome::ErrorBox { title, content }` the app shows
    an error box. An `invoke` on the same channel is answered with `log.renderer_invoke(&payload)`.
    A panic shows an error box too, with `log::panic_stack`.
15. When `prepared.log_ipc` (not packaged, not development): `log.set_ipc(Some(sender))` with a
    sender that hands the value to every window's page as the event `log::ipc::CHANNEL`, and does
    not log.
16. The updater's AppImage install goes through `appimage_name::do_install_keeping_app_image_name`
    (the updater implements `AppImageInstaller`).
17. `Log::end` (or `Log::flush`) before the process ends at once (`std::process::exit`), so no line
    reaches the console and not the file.

## Golden files

tests/golden holds recorded reference data: `main_log.json` (main.log, the console and the `ipc`
transport, from electron-log 5.4.3), `ipc_rejection.json` (the "(ipc)" line for 20 kinds of
rejection), `operating_system_name.json` (59 platform and release pairs) and `url_scheme.json` (the
Linux desktop entry for 9 AppImage paths).

macOS and Linux code (`paths/mac.rs`, `paths/linux.rs`, the locale's macOS and Linux parts,
`url_scheme.rs`' Launch Services calls, `log/time.rs`' `localtime_r`, `bootstrap.rs`' `uname`) has
unit tests of its rules that run anywhere; it has not been compared with a running program on those
systems.
