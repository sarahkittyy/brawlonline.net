// A small DevTools-protocol client for a launcher's page: the Electron launcher and the Tauri one
// (WebView2) both open a debugging port with PPO_REMOTE_DEBUGGING_PORT in test mode.
export async function connect(port) {
  const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  const page = targets.find((t) => t.type === "page" && !t.url.startsWith("devtools:"));
  if (!page) {
    throw new Error(`No page on port ${port}`);
  }
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    ws.onopen = resolve;
    ws.onerror = () => reject(new Error(`Could not connect to the page on port ${port}`));
  });
  let nextId = 1;
  const waiting = new Map();
  const events = [];
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && waiting.has(msg.id)) {
      waiting.get(msg.id)(msg);
      waiting.delete(msg.id);
    } else if (msg.method) {
      events.push(msg);
    }
  };
  const send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = nextId++;
      // A page that does not answer fails the call: nothing here waits without an end.
      const timer = setTimeout(() => {
        waiting.delete(id);
        reject(new Error(`${method}: no answer from the page on port ${port} in 60 s`));
      }, 60_000);
      waiting.set(id, (msg) => {
        clearTimeout(timer);
        if (msg.error) {
          reject(new Error(`${method}: ${msg.error.message}`));
        } else {
          resolve(msg.result);
        }
      });
      ws.send(JSON.stringify({ id, method, params }));
    });
  return {
    url: page.url,
    send,
    events,
    /** The value of a JavaScript expression in the page (a promise is awaited). */
    async evaluate(expression) {
      const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
      if (r.exceptionDetails) {
        throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
      }
      return r.result.value;
    },
    /** A PNG of the page at `width` x `height` CSS pixels, whatever the window's size. */
    async screenshot(width, height) {
      if (width && height) {
        await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
      }
      // Time to lay out at the new size. (Not requestAnimationFrame: a window covered by another
      // gets no frames, and a capture of it would wait for ever, so it is brought to the front.)
      await send("Page.bringToFront");
      await this.evaluate("new Promise(r => setTimeout(() => r(1), 250))");
      const r = await send("Page.captureScreenshot", { format: "png" });
      if (width && height) {
        await send("Emulation.clearDeviceMetricsOverride");
      }
      return Buffer.from(r.data, "base64");
    },
    close: () => ws.close(),
  };
}
