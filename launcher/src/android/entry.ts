// entry.ts - the Android WebView bundle's first module (ANDROID.md): the desktop preload, run in the page itself,
// puts `window.electron` in place (its `electron` import is src/android/electron_shim.ts), then the renderer starts.
import "../main/preload";
