/* eslint-disable */
// What a script can tell about the window and the web view around the page (src-tauri/app/PORT_NOTES.md).
// `engine` is what the two browser engines themselves answer differently (Electron 34 is Chromium 132,
// WebView2 is the installed Edge): it is printed by `parity.mjs eval`, not compared.
(async () => {
  // `window.focused` and `window.visibility`: whichever window is in front (Chromium hides a covered one).
  const out = { __ignore: ["engine", "window.focused", "window.visibility", "storage.usage"] };
  const tryIt = async (f) => {
    try {
      return await f();
    } catch (x) {
      return { threw: `${x.name}: ${x.message}` };
    }
  };

  // ---- where the page is ----
  out.location = {
    href: location.href.replace(/#.*/, ""),
    origin: location.origin,
    protocol: location.protocol,
    host: location.host,
    title: document.title,
    referrer: document.referrer,
    secure: isSecureContext,
    isolated: crossOriginIsolated,
    baseURI: document.baseURI.replace(/#.*/, ""),
    opener: window.opener === null,
    top: window.top === window,
    historyLength: history.length > 0,
  };

  // ---- who the page says it is ----
  out.navigator = {
    userAgent: navigator.userAgent.replace(/Chrome\/[\d.]+/, "Chrome/N").replace(/Edg\/[\d.]+/, "Edg/N"),
    language: navigator.language,
    languages: navigator.languages,
    platform: navigator.platform,
    vendor: navigator.vendor,
    cookieEnabled: navigator.cookieEnabled,
    onLine: navigator.onLine,
    webdriver: navigator.webdriver,
    pdfViewerEnabled: navigator.pdfViewerEnabled,
    maxTouchPoints: navigator.maxTouchPoints,
    hardwareConcurrency: navigator.hardwareConcurrency,
    doNotTrack: navigator.doNotTrack,
    plugins: [...navigator.plugins].map((p) => p.name),
    brands: navigator.userAgentData ? navigator.userAgentData.brands.map((b) => b.brand).filter((b) => !/Not/.test(b)).sort() : null,
    uaPlatform: navigator.userAgentData ? navigator.userAgentData.platform : null,
    locale: Intl.DateTimeFormat().resolvedOptions().locale,
    timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    numberFormat: (1234567.891).toLocaleString(),
    dateFormat: new Date(Date.UTC(2026, 0, 2, 3, 4, 5)).toLocaleString(undefined, { timeZone: "UTC" }),
  };

  // ---- the window, as the page measures it ----
  out.window = {
    devicePixelRatio,
    inner: [innerWidth, innerHeight],
    outer: [outerWidth, outerHeight],
    client: [document.documentElement.clientWidth, document.documentElement.clientHeight],
    visualViewport: [visualViewport.width, visualViewport.height, visualViewport.scale],
    screen: [screen.width, screen.height, screen.availWidth, screen.availHeight, screen.colorDepth],
    visibility: document.visibilityState,
    focused: document.hasFocus(),
    fullscreenEnabled: document.fullscreenEnabled,
    fullscreenElement: document.fullscreenElement === null,
    name: window.name,
    media: Object.fromEntries(
      [
        "(prefers-color-scheme: dark)",
        "(prefers-reduced-motion: reduce)",
        "(prefers-contrast: more)",
        "(forced-colors: active)",
        "(pointer: fine)",
        "(hover: hover)",
        "(display-mode: browser)",
        "(display-mode: standalone)",
        "(dynamic-range: high)",
        "(color-gamut: p3)",
        "(overflow-block: scroll)",
        "(update: fast)",
      ].map((q) => [q, matchMedia(q).matches]),
    ),
  };

  // ---- what the page is allowed without asking ----
  const permission = (name, extra = {}) =>
    tryIt(async () => (await navigator.permissions.query({ name, ...extra })).state);
  out.permissions = {
    notification: Notification.permission,
    notifications: await permission("notifications"),
    clipboardRead: await permission("clipboard-read"),
    clipboardWrite: await permission("clipboard-write"),
    microphone: await permission("microphone"),
    camera: await permission("camera"),
    geolocation: await permission("geolocation"),
    midi: await permission("midi"),
    persistentStorage: await permission("persistent-storage"),
    localFonts: await permission("local-fonts"),
    windowManagement: await permission("window-management"),
    persisted: await tryIt(() => navigator.storage.persisted()),
  };

  // ---- what the shell adds to the page's globals ----
  // Names the page's own code and its engine version do not explain: Electron's preload leaves
  // `electron` and `__electronLog`; a web view may leave more.
  const shellNames = /^(electron|__electronLog|chrome|ipc|external|__TAURI|__PPO|__WRY|_tauri|__tauri)/i;
  out.globals = {
    shell: Object.getOwnPropertyNames(window)
      .filter((n) => shellNames.test(n))
      .sort(),
    chrome: typeof chrome === "object" ? Object.getOwnPropertyNames(chrome).sort() : typeof chrome,
    enumerable: Object.keys(window)
      .filter((n) => shellNames.test(n))
      .sort(),
    process: typeof process,
    require: typeof require,
    module: typeof module,
  };

  // ---- text input ----
  const input = document.createElement("input");
  const area = document.createElement("textarea");
  const editable = document.createElement("div");
  editable.contentEditable = "true";
  out.input = {
    spellcheck: [input.spellcheck, area.spellcheck, editable.spellcheck],
    autocomplete: input.autocomplete,
    writingSuggestions: [input.writingSuggestions ?? null, area.writingSuggestions ?? null],
    userSelect: getComputedStyle(document.body).userSelect,
    userDrag: getComputedStyle(document.body).webkitUserDrag ?? null,
    caret: getComputedStyle(document.body).caretColor !== "",
  };

  // ---- scrolling ----
  const box = document.createElement("div");
  box.style.cssText = "position:fixed;left:-500px;top:0;width:200px;height:100px;overflow:scroll";
  box.innerHTML = '<div style="height:400px;width:400px"></div>';
  document.body.appendChild(box);
  const plain = document.createElement("div");
  plain.className = "ppo-probe-plain";
  plain.style.cssText = "position:fixed;left:-500px;top:200px;width:200px;height:100px;overflow:scroll;all:revert;position:fixed;left:-500px;overflow:scroll;width:200px;height:100px";
  document.body.appendChild(plain);
  const bar = (el, part) => {
    const s = getComputedStyle(el, part);
    // (Colours to three places: the two engines' colour arithmetic differs in the sixth.)
    const colour = s.backgroundColor.replace(/\d+\.\d+/g, (n) => String(Math.round(Number(n) * 1000) / 1000));
    return { width: s.width, height: s.height, background: colour, radius: s.borderRadius };
  };
  out.scroll = {
    // The classic bar takes room in the box; an overlay bar takes none.
    barInBox: [box.offsetWidth - box.clientWidth, box.offsetHeight - box.clientHeight],
    barInPage: innerWidth - document.documentElement.clientWidth,
    scrollbar: bar(box, "::-webkit-scrollbar"),
    thumb: bar(box, "::-webkit-scrollbar-thumb"),
    track: bar(box, "::-webkit-scrollbar-track"),
    scrollbarWidth: getComputedStyle(box).scrollbarWidth,
    scrollbarColor: getComputedStyle(box).scrollbarColor,
    scrollbarGutter: getComputedStyle(box).scrollbarGutter,
    behavior: getComputedStyle(document.documentElement).scrollBehavior,
    overscroll: [getComputedStyle(document.documentElement).overscrollBehaviorX, getComputedStyle(document.body).overscrollBehaviorY],
    colorScheme: getComputedStyle(document.documentElement).colorScheme,
  };
  box.remove();
  plain.remove();

  // ---- fonts: which are loaded, and how wide text comes out in each ----
  await document.fonts.ready;
  const canvas = document.createElement("canvas");
  const context = canvas.getContext("2d");
  const sample = "Brawl Online 0123456789 ÅÉß ポケモン";
  const families = [...new Set([...document.fonts].map((f) => f.family.replace(/"/g, "")))].sort();
  const bodyFont = getComputedStyle(document.body).fontFamily;
  const width = (font) => {
    context.font = font;
    const m = context.measureText(sample);
    return [m.width, m.actualBoundingBoxAscent, m.actualBoundingBoxDescent].map((n) => Math.round(n * 1000) / 1000);
  };
  out.fonts = {
    body: bodyFont,
    bodySize: getComputedStyle(document.body).fontSize,
    smoothing: getComputedStyle(document.body).webkitFontSmoothing ?? null,
    rendering: getComputedStyle(document.body).textRendering,
    faces: [...document.fonts].map((f) => `${f.family} ${f.weight} ${f.style} ${f.status}`).sort(),
    widths: Object.fromEntries(
      [...families, "sans-serif", "serif", "monospace", "system-ui", "Segoe UI", "Arial"].map((f) => [
        f,
        [width(`16px "${f}"`), width(`bold 13px "${f}"`)],
      ]),
    ),
    bodyWidth: width(`14px ${bodyFont}`),
  };

  // ---- how the page was served (main/app_scheme.ts) ----
  const served = async (url, init) =>
    tryIt(async () => {
      const r = await fetch(url, init);
      const body = await r.arrayBuffer();
      return {
        status: r.status,
        statusText: r.statusText,
        type: r.type,
        bytes: body.byteLength,
        text: body.byteLength < 64 ? new TextDecoder().decode(body) : undefined,
        headers: [...r.headers].map(([k, v]) => `${k}: ${/^(date|last-modified|etag|content-length)$/i.test(k) ? "…" : v}`).sort(),
      };
    });
  const page = `${location.origin}/`;
  const script = document.querySelector("script[src]");
  const nav = performance.getEntriesByType("navigation")[0];
  out.served = {
    index: await served(`${page}index.html`),
    script: script ? await served(script.src, { method: "HEAD" }).then((r) => ({ ...r, bytes: undefined })) : null,
    missing: await served(`${page}no-such-file.js`),
    outside: await served(`${page}..%2f..%2fpackage.json`),
    folder: await served(`${page}`),
    navigation: nav ? { type: nav.type, protocol: nav.nextHopProtocol, status: nav.responseStatus ?? null } : null,
    documentPolicy: document.featurePolicy ? document.featurePolicy.allowsFeature("fullscreen") : null,
    contentType: document.contentType,
    charset: document.characterSet,
    compatMode: document.compatMode,
    csp: [...document.querySelectorAll("meta[http-equiv]")].map((m) => `${m.httpEquiv}: ${m.content}`),
  };

  // ---- what the page keeps in the profile ----
  out.storage = {
    localStorageKeys: Object.keys(localStorage).sort(),
    sessionStorageKeys: Object.keys(sessionStorage).sort(),
    cookies: document.cookie
      .split(";")
      .map((c) => c.trim().split("=")[0])
      .filter(Boolean)
      .sort(),
    indexedDB: await tryIt(async () => (await indexedDB.databases()).map((d) => `${d.name} v${d.version}`).sort()),
    caches: await tryIt(async () => (await caches.keys()).sort()),
    serviceWorkers: await tryIt(async () => (navigator.serviceWorker ? (await navigator.serviceWorker.getRegistrations()).length : null)),
    usage: await tryIt(async () => (await navigator.storage.estimate()).usage),
  };

  // ---- the engine: differs with the browser's version, listed and not compared ----
  out.engine = {
    userAgent: navigator.userAgent,
    brands: navigator.userAgentData ? navigator.userAgentData.brands : null,
    globals: Object.getOwnPropertyNames(window).length,
    // Capped at 8 in Chromium 132, at 32 in newer ones.
    deviceMemory: navigator.deviceMemory,
    quota: await tryIt(async () => (await navigator.storage.estimate()).quota),
    canPlay: Object.fromEntries(
      ['audio/wav', 'audio/mpeg', 'audio/ogg; codecs="vorbis"', 'audio/mp4; codecs="mp4a.40.2"', 'video/mp4; codecs="avc1.42E01E"', 'video/webm; codecs="vp9"', 'video/mp4; codecs="hev1.1.6.L93.B0"'].map((t) => [
        t,
        document.createElement("video").canPlayType(t),
      ]),
    ),
  };
  return out;
})()
