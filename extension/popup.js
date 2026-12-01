// The popup: is glintd up, is this site on, the tab's last failure, and a way into Glint.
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
const page = tab ? session["tab:" + tab.id] : null;

const ago = (ts) => {
  const s = Math.max(0, Math.round((Date.now() - Date.parse(ts)) / 1000));
  return s < 60 ? `${s} s ago` : s < 3600 ? `${Math.round(s / 60)} min ago` : `${Math.round(s / 3600)} h ago`;
};
const runUrl = (project, run) => `${base}/#/project/${encodeURIComponent(project || "default")}/runs/${encodeURIComponent(run)}`;
const open = (url) => chrome.tabs.create({ url, index: tab ? tab.index + 1 : undefined });

// ---- glintd
async function status() {
  const el = $("status"), text = $("status-text");
  let up = false;
  try {
    up = (await fetch(base + "/v1/browser.js", { method: "HEAD", cache: "no-store" })).ok;
  } catch {
    up = false;
  }
  const last = session.status;
  const refused = up && last && last.state === "refused" && Date.now() - last.at < 10 * 60 * 1000;
  el.className = "status " + (refused ? "refused" : up ? "up" : "down");
  text.textContent = up ? (refused ? "glintd refuses events" : "glintd is running") : "glintd is not running";
  el.title = base;
  if (refused) {
    $("refused").hidden = false;
    $("refused").textContent = `glintd did not take this extension's events. Add ${location.origin} under Settings → Browser pages → Accept browser extensions.`;
  } else if (!up) {
    $("refused").hidden = false;
    $("refused").textContent = `Nothing answers at ${base}. Start the Glint app, or run glint install.`;
  }
}
status();

// ---- this site
if (!origin) {
  $("no-site").hidden = false;
} else {
  $("site").hidden = false;
  $("origin").textContent = origin;
  $("enabled").checked = !!site;
  $("on").hidden = !site;
  $("project").value = site?.project || "";
  $("all-sites").checked = await chrome.permissions.contains(ALL);

  $("enabled").addEventListener("change", async (ev) => {
    const on = ev.target.checked;
    if (on) {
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
    $("reload-note").hidden = false;
    await chrome.tabs.reload(tab.id);
    window.close();
  });

  $("project").addEventListener("change", async (ev) => {
    await chrome.runtime.sendMessage({ type: "project", origin, project: ev.target.value });
    const now = await chrome.storage.local.get({ sites: {} });
    ev.target.value = now.sites[origin]?.project || "";
    $("not-yet").hidden = false;
    $("not-yet").textContent = "The new name applies from the next page load.";
  });

  $("all-sites").addEventListener("change", async (ev) => {
    if (ev.target.checked) ev.target.checked = await chrome.permissions.request(ALL);
    else await chrome.permissions.remove(ALL).catch(() => {});
  });

  if (site && page && page.origin === origin) {
    const last = page.last;
    if (last) {
      $("failure").hidden = false;
      $("failure-title").textContent = last.title;
      const where = last.file ? `${String(last.file).replace(/^https?:\/\/[^/]+/, "")}${last.line ? ":" + last.line : ""} · ` : "";
      $("failure-meta").textContent = `${where}${ago(last.ts)}${page.failures > 1 ? ` · ${page.failures} failures on this page` : ""}`;
      $("open-failure").addEventListener("click", () => open(runUrl(last.project, last.run)));
    } else {
      $("quiet").hidden = false;
    }
    $("open-run").addEventListener("click", () => open(runUrl(page.project, page.run)));
  } else if (site) {
    $("not-yet").hidden = false;
  }
}

// ---- footer
$("open-glint").addEventListener("click", () => open(base + "/"));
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
