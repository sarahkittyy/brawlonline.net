/* eslint-disable */
// game-asset://cache/ as the page uses it: pictures, CSS backgrounds, fonts and sounds from the
// extracted asset cache (game_assets/protocol.ts). The files come from `node fixtures.mjs <userData>`
// run for both launchers' profiles before this.
(async () => {
  const base = "game-asset://cache/parity%20probe/";
  // `types`: Electron's page reads these answers as its own origin's ("basic"); a web view's reads
  // them as another origin's that allows it ("cors"). Same bytes, same headers shown.
  const out = { __ignore: ["types"], types: {} };
  const tryIt = async (f) => {
    try {
      return await f();
    } catch (x) {
      return { threw: `${x.name}: ${x.message}` };
    }
  };
  const fetched = (url) =>
    tryIt(async () => {
      const r = await fetch(url);
      const body = new Uint8Array(await r.arrayBuffer());
      out.types[url] = r.type;
      return {
        status: r.status,
        statusText: r.statusText,
        bytes: body.length,
        sum: body.reduce((a, b) => (a * 31 + b) >>> 0, 7),
        headers: [...r.headers].map(([k, v]) => `${k}: ${/^(date|last-modified)$/i.test(k) ? "…" : v}`).sort(),
      };
    });
  out.fetch = {
    png: await fetched(`${base}dot.png`),
    wav: await fetched(`${base}tone.wav`),
    json: await fetched(`${base}list.json`),
    ttf: await fetched(`${base}face.ttf`),
    bin: await fetched(`${base}data.bin`),
    missing: await fetched(`${base}nothing.png`),
    folder: await fetched(base),
    outside: await fetched("game-asset://cache/..%2f..%2fSettings"),
    otherHost: await fetched("game-asset://elsewhere/parity%20probe/dot.png"),
  };
  out.json = await tryIt(async () => (await fetch(`${base}list.json`)).json());

  // <img>
  out.image = await tryIt(
    () =>
      new Promise((resolve) => {
        const image = new Image();
        image.onload = () => resolve([image.naturalWidth, image.naturalHeight]);
        image.onerror = () => resolve("error");
        image.src = `${base}dot.png?image`;
      }),
  );
  // The picture's pixels, read back: a canvas stays readable only if the scheme allows it (corsEnabled).
  out.canvas = await tryIt(
    () =>
      new Promise((resolve) => {
        const image = new Image();
        image.crossOrigin = "anonymous";
        image.onload = () => {
          const canvas = document.createElement("canvas");
          canvas.width = image.naturalWidth;
          canvas.height = image.naturalHeight;
          const context = canvas.getContext("2d");
          context.drawImage(image, 0, 0);
          try {
            resolve([...context.getImageData(0, 0, 1, 1).data]);
          } catch (x) {
            resolve(`tainted: ${x.name}`);
          }
        };
        image.onerror = () => resolve("error");
        image.src = `${base}dot.png?canvas`;
      }),
  );
  // CSS url(): an element whose content is the picture takes the picture's size once it has loaded.
  out.css = await tryIt(async () => {
    const box = document.createElement("div");
    box.style.cssText = `position:fixed;left:-100px;top:0;display:inline-block;content:url("${base}dot.png?css")`;
    document.body.appendChild(box);
    for (let i = 0; i < 40 && box.offsetWidth !== 2; i++) {
      await new Promise((r) => setTimeout(r, 50));
    }
    const size = [box.offsetWidth, box.offsetHeight];
    box.remove();
    return size;
  });
  // @font-face
  out.font = await tryIt(async () => {
    const face = new FontFace("ParityProbe", `url("${base}face.ttf")`);
    await face.load();
    document.fonts.add(face);
    const context = document.createElement("canvas").getContext("2d");
    context.font = '20px "ParityProbe"';
    const width = context.measureText("Brawl Online").width;
    document.fonts.delete(face);
    return { status: face.status, width: Math.round(width * 100) / 100 };
  });
  // <audio>: the chat and invite sounds play without the player having clicked anything.
  out.audio = await tryIt(async () => {
    const audio = new Audio(`${base}tone.wav`);
    audio.volume = 0;
    await new Promise((resolve, reject) => {
      audio.oncanplaythrough = resolve;
      audio.onerror = () => reject(new Error(`media error ${audio.error && audio.error.code}`));
      setTimeout(() => reject(new Error("not loaded in 5 s")), 5000);
    });
    const played = await audio.play().then(
      () => "played",
      (x) => `refused: ${x.name}`,
    );
    audio.pause();
    return { duration: Math.round(audio.duration * 1000), played, seekable: audio.seekable.length };
  });
  return out;
})()
