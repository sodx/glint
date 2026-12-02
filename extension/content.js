// Runs at document_start on the sites turned on in the popup, in the extension's own world
// (ADR 0009, 0010). The browser script runs in the page's world (main.js, glint.js); this passes
// the batches of events it hands over (`glint:events` DOM events) to the service worker, which
// posts them to glintd, and tells the service worker the page's trace for its requests.
(() => {
  if (window.__glintExtension) return;
  window.__glintExtension = true;
  const send = (msg) => {
    try {
      return chrome.runtime.sendMessage(msg);
    } catch {
      return Promise.resolve(null); // the extension was reloaded: this page keeps running without it
    }
  };

  document.addEventListener("glint:events", (ev) => {
    if (typeof ev.detail === "string") send({ type: "events", body: ev.detail }).catch(() => {});
  });

  // The browser script announces its trace when it starts, and again when asked (if it ran first).
  let told = false;
  const hello = (trace) => {
    if (told || typeof trace !== "string") return;
    told = true;
    send({ type: "hello", trace })
      .then((page) => {
        // A site whose popup switch is off sends only warnings, errors and failed requests.
        if (page && page.capture === "failures") document.dispatchEvent(new CustomEvent("glint:capture", { detail: "failures" }));
      })
      .catch(() => {});
  };
  document.addEventListener("glint:trace", (ev) => hello(ev.detail));
  document.dispatchEvent(new CustomEvent("glint:ask"));
})();
