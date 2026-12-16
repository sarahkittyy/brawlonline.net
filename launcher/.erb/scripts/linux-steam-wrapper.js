// The sh script the Linux package starts the launcher with (src-tauri/packaging/linux/package.mjs
// puts it under the program's name, with the program beside it as <name>.bin).
//
// Steam starts a non-Steam game with its overlay in LD_PRELOAD
// (ubuntu12_32/ and ubuntu12_64/gameoverlayrenderer.so), which is for games, not the launcher (bug
// report #47: with it preloaded, the AppImage aborted before any launcher code ran). The wrapper
// takes only the overlay out of LD_PRELOAD and saves the original value in PPO_STEAM_LD_PRELOAD,
// which the launcher gives back to Dolphin (src-tauri/crates/dolphin_base/src/app_image_env).
function wrapperScript(realName) {
  return `#!/bin/sh
# Brawl Online: start the launcher without Steam's overlay preloaded (see
# .erb/scripts/linux-steam-wrapper.js); Dolphin gets it back.
case \${LD_PRELOAD-} in
*gameoverlayrenderer.so*)
  ppo_kept=
  ppo_ifs=$IFS
  IFS=': '
  set -f
  for ppo_lib in $LD_PRELOAD; do
    case $ppo_lib in
    '' | *gameoverlayrenderer.so) ;;
    *) ppo_kept=\${ppo_kept:+$ppo_kept:}$ppo_lib ;;
    esac
  done
  set +f
  IFS=$ppo_ifs
  PPO_STEAM_LD_PRELOAD=$LD_PRELOAD
  export PPO_STEAM_LD_PRELOAD
  if [ -n "$ppo_kept" ]; then
    LD_PRELOAD=$ppo_kept
    export LD_PRELOAD
  else
    unset LD_PRELOAD
  fi
  unset ppo_kept ppo_ifs ppo_lib
  ;;
esac
case $0 in
*/*) ppo_dir=\${0%/*} ;;
*) ppo_dir=. ;;
esac
exec "$ppo_dir/${realName}" "$@"
`;
}

module.exports.wrapperScript = wrapperScript;
