// Glint's service worker (ADR 0009). It keeps which sites are turned on, gives each page of those
// sites a W3C trace, puts that trace in the tab's requests (declarativeNetRequest), forwards the
// page's events to glintd and remembers the tab's last failure for the popup.
//
// Storage: chrome.storage.local {base, sites: {origin: {project}}}; chrome.storage.session
// {"tab:<id>": {documentId, origin, trace, project, run, failures, last}, status: {...}}.

const DEFAULT_BASE = "http://127.0.0.1:23600";
const MAX_BODY = 2 * 1024 * 1024;

async function settings() {
  const s = await chrome.storage.local.get({ base: DEFAULT_BASE, sites: {} });
  return { base: String(s.base || DEFAULT_BASE).replace(/\/+$/, ""), sites: s.sites || {} };
}

const originOf = (url) => {
  try {
    const u = new URL(url);
    return u.protocol === "http:" || u.protocol === "https:" ? u.origin : null;
  } catch {
    return null;
  }
};

const hex = (bytes) => Array.from(crypto.getRandomValues(new Uint8Array(bytes)), (b) => b.toString(16).padStart(2, "0")).join("");

// "shop.ddev.site" → "shop"; "127.0.0.1" stays whole.
export const defaultProject = (origin) => {
  const host = new URL(origin).hostname;
  return /^[\d.]+$|^\[/.test(host) ? host : host.split(".")[0];
};

const contentScriptId = (origin) => "site:" + origin;

// ---- sites

async function registerSite(origin) {
  const id = contentScriptId(origin);
  const existing = await chrome.scripting.getRegisteredContentScripts({ ids: [id] });
  if (existing.length) return;
  await chrome.scripting.registerContentScripts([{ id, matches: [origin + "/*"], js: ["content.js"], runAt: "document_start", allFrames: false, persistAcrossSessions: true }]);
}

async function enableSite(origin, project) {
  const s = await settings();
  s.sites[origin] = { project: project || s.sites[origin]?.project || defaultProject(origin) };
  await chrome.storage.local.set({ sites: s.sites });
  await registerSite(origin);
}

async function disableSite(origin) {
  const s = await settings();
  delete s.sites[origin];
  await chrome.storage.local.set({ sites: s.sites });
  await chrome.scripting.unregisterContentScripts({ ids: [contentScriptId(origin)] }).catch(() => {});
  const tabs = await chrome.storage.session.get(null);
  for (const [k, v] of Object.entries(tabs)) {
    if (k.startsWith("tab:") && v.origin === origin) await forgetTab(+k.slice(4));
  }
}

// Content scripts registered at runtime survive restarts, but not a reload of the extension
// from chrome://extensions in every Chrome version: register what is missing on start.
async function restore() {
  const s = await settings();
  for (const origin of Object.keys(s.sites)) {
    const ok = await chrome.permissions.contains({ origins: [origin + "/*"] });
    if (ok) await registerSite(origin).catch(() => {});
  }
}
chrome.runtime.onStartup.addListener(restore);
chrome.runtime.onInstalled.addListener(restore);

// ---- traces

// One rule per tab, id = tab id: traceparent on the fetch and XHR calls the site's pages make.
async function setRule(tabId, origin, trace) {
  const host = new URL(origin).hostname;
  await chrome.declarativeNetRequest.updateSessionRules({
    removeRuleIds: [tabId],
    addRules: [
      {
        id: tabId,
        priority: 1,
        action: { type: "modifyHeaders", requestHeaders: [{ header: "traceparent", operation: "set", value: `00-${trace}-${hex(8)}-01` }] },
        condition: { tabIds: [tabId], initiatorDomains: [host], resourceTypes: ["xmlhttprequest"] },
      },
    ],
  });
}

async function forgetTab(tabId) {
  await chrome.declarativeNetRequest.updateSessionRules({ removeRuleIds: [tabId] }).catch(() => {});
  await chrome.storage.session.remove("tab:" + tabId);
  chrome.action.setBadgeText({ tabId, text: "" }).catch(() => {});
}

// The page's trace: made once per document, by whichever comes first, the navigation or the
// content script. Serialised per tab so both never make one.
const locks = new Map();
function perTab(tabId, fn) {
  const prev = locks.get(tabId) || Promise.resolve();
  const next = prev.then(fn, fn);
  locks.set(tabId, next.catch(() => {}));
  return next;
}

function pageFor(tabId, documentId, url) {
  return perTab(tabId, async () => {
    const origin = originOf(url);
    const { sites } = await settings();
    if (!origin || !sites[origin]) {
      await forgetTab(tabId);
      return null;
    }
    const key = "tab:" + tabId;
    const had = (await chrome.storage.session.get(key))[key];
    if (had && had.documentId === documentId && had.origin === origin) return had;
    const trace = hex(16);
    const page = { documentId, origin, trace, project: sites[origin].project, run: "browser-" + trace, url, failures: 0, last: null };
    await setRule(tabId, origin, trace);
    await chrome.storage.session.set({ [key]: page });
    chrome.action.setBadgeText({ tabId, text: "" }).catch(() => {});
    return page;
  });
}

chrome.webNavigation.onBeforeNavigate.addListener((d) => {
  if (d.frameId !== 0) return;
  // The old page's trace must not reach the new page's first requests.
  perTab(d.tabId, () => chrome.declarativeNetRequest.updateSessionRules({ removeRuleIds: [d.tabId] }).catch(() => {}));
});
chrome.webNavigation.onCommitted.addListener((d) => {
  if (d.frameId !== 0) return;
  pageFor(d.tabId, d.documentId, d.url).catch(() => {});
});
chrome.tabs.onRemoved.addListener((tabId) => forgetTab(tabId));

// ---- events

async function setStatus(status) {
  await chrome.storage.session.set({ status: { ...status, at: Date.now() } });
}

// A failure is what glintd counts as one: an exception, or a log at error level.
export function failures(events) {
  return events.filter((e) => e && (e.kind === "core.exception" || (e.kind === "core.log" && e.meta && e.meta.level === "error")));
}

const title = (e) => {
  if (e.kind === "core.exception") return `${e.payload?.class || "Error"}: ${e.payload?.message || ""}`.slice(0, 300);
  return String(e.payload?.message || e.kind).slice(0, 300);
};

async function forward(tabId, body) {
  if (typeof body !== "string" || body.length > MAX_BODY) return;
  let events;
  try {
    events = JSON.parse(body);
  } catch {
    return;
  }
  if (!Array.isArray(events) || !events.length) return;
  const { base } = await settings();
  try {
    const res = await fetch(base + "/v1/events", { method: "POST", headers: { "content-type": "application/json" }, body });
    if (res.ok) await setStatus({ state: "up" });
    else await setStatus({ state: res.status === 403 ? "refused" : "error", detail: (await res.text()).slice(0, 300) });
  } catch {
    await setStatus({ state: "down" });
  }
  const failed = failures(events);
  if (!failed.length) return;
  await perTab(tabId, async () => {
    const key = "tab:" + tabId;
    const page = (await chrome.storage.session.get(key))[key];
    if (!page) return;
    const e = failed[failed.length - 1];
    page.failures += failed.length;
    page.last = { title: title(e), kind: e.kind, ts: e.ts || new Date().toISOString(), run: e.run || page.run, project: e.project || page.project, file: e.origin?.file, line: e.origin?.line };
    await chrome.storage.session.set({ [key]: page });
    chrome.action.setBadgeBackgroundColor({ tabId, color: "#d1343b" }).catch(() => {});
    chrome.action.setBadgeText({ tabId, text: page.failures > 99 ? "99+" : String(page.failures) }).catch(() => {});
  });
}

chrome.runtime.onMessage.addListener((msg, sender, reply) => {
  if (sender.id !== chrome.runtime.id) return false;
  const fromTab = !!sender.tab && sender.frameId === 0;
  // Only the extension's own pages (the popup) change settings; a page's content script cannot.
  const fromPopup = !sender.tab && String(sender.url || "").startsWith(chrome.runtime.getURL(""));
  (async () => {
    switch (msg && msg.type) {
      case "hello": {
        if (!fromTab) return null;
        const page = await pageFor(sender.tab.id, sender.documentId, sender.url || sender.tab.url);
        if (!page) return null;
        const { base } = await settings();
        return { base, trace: page.trace, project: page.project };
      }
      case "events":
        if (fromTab) await forward(sender.tab.id, msg.body);
        return null;
      // From the popup.
      case "enable":
        if (!fromPopup) return null;
        await enableSite(msg.origin, msg.project);
        return { ok: true };
      case "disable":
        if (!fromPopup) return null;
        await disableSite(msg.origin);
        return { ok: true };
      case "project": {
        if (!fromPopup) return null;
        const s = await settings();
        if (s.sites[msg.origin]) {
          s.sites[msg.origin].project = String(msg.project || "").trim() || defaultProject(msg.origin);
          await chrome.storage.local.set({ sites: s.sites });
        }
        return { ok: true };
      }
      default:
        return null;
    }
  })().then(reply, () => reply(null));
  return true;
});
