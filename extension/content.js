// Runs at document_start on the sites turned on in the popup (isolated world, ADR 0009). It adds
// glintd's browser script to the page with the page's trace, and passes the batches of events the
// script hands over (`glint:events` DOM events) to the service worker, which posts them to glintd.
(() => {
  if (window.__glintExtension) return;
  window.__glintExtension = true;

  document.addEventListener("glint:events", (ev) => {
    if (typeof ev.detail !== "string") return;
    try {
      chrome.runtime.sendMessage({ type: "events", body: ev.detail }).catch(() => {});
    } catch {
      // the extension was reloaded: this page keeps running without it
    }
  });

  chrome.runtime
    .sendMessage({ type: "hello" })
    .then((page) => {
      if (!page || !page.base || !page.trace) return;
      const s = document.createElement("script");
      s.src = page.base + "/v1/browser.js";
      s.dataset.transport = "event";
      s.dataset.trace = page.trace;
      if (page.project) s.dataset.project = page.project;
      s.onerror = () => console.info(`Glint: could not load ${s.src}. Is glintd running? A Content-Security-Policy script-src that leaves out ${page.base} also blocks it.`);
      (document.head || document.documentElement).appendChild(s);
    })
    .catch(() => {});
})();
