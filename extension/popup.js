// The popup. Answer first (PRODUCT.md principle 0): one line says what matters on this tab, with
// its one action; the site switch follows, and the rarely changed settings sit behind a disclosure.
const $ = (id) => document.getElementById(id);
const DEFAULT_BASE = "http://127.0.0.1:23600";
const ALL = { origins: ["<all_urls>"] };

const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
const origin = (() => {
  try {
    const u = new URL(tab?.url || "");
    return u.protocol === "http:" || u.protocol === "https:" ? u.origin : null;
  } catch {
    return null;
  }
})();
const local = await chrome.storage.local.get({ base: DEFAULT_BASE, sites: {} });
const base = String(local.base || DEFAULT_BASE).replace(/\/+$/, "");
const site = origin ? local.sites[origin] : null;
const session = await chrome.storage.session.get(null);
const page = tab && site ? session["tab:" + tab.id] : null;
const ours = page && page.origin === origin ? page : null;

const ago = (ts) => {
  const s = Math.max(0, Math.round((Date.now() - Date.parse(ts)) / 1000));
  return s < 60 ? `${s} s ago` : s < 3600 ? `${Math.round(s / 60)} min ago` : `${Math.round(s / 3600)} h ago`;
};
const runUrl = (project, run) => `${base}/#/project/${encodeURIComponent(project || "default")}/runs/${encodeURIComponent(run)}`;
const open = (url) => chrome.tabs.create({ url, index: tab ? tab.index + 1 : undefined });

/** The answer line: state (fail, down, ok, quiet), glyph, sentence, an optional sub line and actions. */
function say(state, glyph, line, sub, actions = [], subMono = false) {
  $("say").className = "say " + state;
  $("say-glyph").setAttribute("href", "#i-" + glyph);
  $("say-line").textContent = line;
  $("say-sub").hidden = !sub;
  // A string, or [text, code] pairs where code parts are set in mono.
  $("say-sub").replaceChildren(...(Array.isArray(sub) ? sub : [sub || ""]).map((part) => {
    if (typeof part === "string") return document.createTextNode(part);
    const c = document.createElement("code");
    c.className = "mono" + (part.block ? " block" : "");
    c.textContent = part.code;
    return c;
  }));
  $("say-sub").classList.toggle("mono", subMono);
  const box = $("say-actions");
  box.replaceChildren(
    ...actions.map(([label, fn, primary]) => {
      const b = document.createElement("button");
      b.className = "btn" + (primary ? " primary" : "");
      b.textContent = label;
      b.addEventListener("click", fn);
      return b;
    }),
  );
  box.hidden = !actions.length;
}

async function glintUp() {
  try {
    return (await fetch(base + "/v1/browser.js", { method: "HEAD", cache: "no-store" })).ok;
  } catch {
    return false;
  }
}

// ---- footer: the address stays reachable in every state, it is how a wrong port gets fixed
$("base").value = base;
$("base").addEventListener("change", async (ev) => {
  const v = ev.target.value.trim().replace(/\/+$/, "") || DEFAULT_BASE;
  // The extension may reach glintd only on this machine (its host permissions).
  if (!/^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?$/.test(v)) {
    ev.target.value = base;
    return;
  }
  await chrome.storage.local.set({ base: v });
  location.reload();
});
$("open-glint").addEventListener("click", () => open(base + "/"));

const up = await glintUp();
const last = session.status;
const refused = up && last && last.state === "refused" && Date.now() - last.at < 10 * 60 * 1000;
if (origin) {
  $("origin").hidden = false;
  $("origin").textContent = origin.replace(/^https?:\/\//, "");
  $("origin").title = origin;
}

if (!up) {
  // One message, one action; nothing that needs Glint is shown.
  say("down", "warn", "Glint is not running.", ["Start the Glint app, or run ", { code: "glint install" }, " in a terminal."], [["Check again", () => location.reload(), true]]);
  $("address").open = base !== DEFAULT_BASE;
} else if (refused) {
  say("down", "warn", "Glint refuses this extension's events.", ["Add it under Settings → Browser pages → Accept browser extensions:", { code: chrome.runtime.getURL("").replace(/\/$/, ""), block: true }], [
    ["Open Settings", () => open(base + "/#/settings"), true],
  ]);
} else if (!origin) {
  say("quiet", "off", "Glint works on http and https pages.");
} else if (!site) {
  say("quiet", "off", "This site does not send to Glint.");
} else if (!ours) {
  say("quiet", "off", "Reload the page to start sending it.", null, [["Reload", () => chrome.tabs.reload(tab.id).then(() => window.close()), true]]);
} else if (ours.last) {
  const l = ours.last;
  const where = l.file ? `${String(l.file).replace(/^https?:\/\/[^/]+/, "")}${l.line ? ":" + l.line : ""}` : "";
  const more = ours.failures > 1 ? `${ours.failures} failures` : "";
  say("fail", "x", l.title, [where, ago(l.ts), more].filter(Boolean).map((x) => x.replace(/ /g, "\u00a0")).join(" · "), [["Open in Glint", () => open(runUrl(l.project, l.run)), true]], true);
} else {
  say("ok", "check", "No failures on this page.", null, [["Open this page's run", () => open(runUrl(ours.project, ours.run))]]);
}

if (up) $("open-glint").hidden = false;

// ---- this site: shown only when Glint answers, since nothing here works without it
if (up && origin) {
  $("site").hidden = false;
  $("enabled").checked = !!site;
  $("settings").hidden = !site;
  $("project").value = site?.project || "";
  $("all-sites").checked = await chrome.permissions.contains(ALL);
  $("capture-all").checked = site?.capture !== false;
  $("capture-all").addEventListener("change", (ev) => chrome.runtime.sendMessage({ type: "capture", origin, all: ev.target.checked }));

  $("enabled").addEventListener("change", async (ev) => {
    if (ev.target.checked) {
      // Must be the first await of the click: Chrome asks only during a user gesture.
      const granted = await chrome.permissions.request({ origins: [origin + "/*"] });
      if (!granted) {
        ev.target.checked = false;
        return;
      }
      await chrome.runtime.sendMessage({ type: "enable", origin });
    } else {
      await chrome.runtime.sendMessage({ type: "disable", origin });
      await chrome.permissions.remove({ origins: [origin + "/*"] }).catch(() => {});
    }
    await chrome.tabs.reload(tab.id);
    window.close();
  });

  $("project").addEventListener("change", async (ev) => {
    await chrome.runtime.sendMessage({ type: "project", origin, project: ev.target.value });
    const now = await chrome.storage.local.get({ sites: {} });
    ev.target.value = now.sites[origin]?.project || "";
  });

  $("all-sites").addEventListener("change", async (ev) => {
    if (ev.target.checked) ev.target.checked = await chrome.permissions.request(ALL);
    else await chrome.permissions.remove(ALL).catch(() => {});
  });
}
