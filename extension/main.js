// Runs in the page's world right before glint.js (the browser script, ADR 0010): tells it that
// Glint's Chrome extension carries its events, so it hands them to the extension instead of
// posting them to glintd from the page's origin.
window.__glintExtension = { transport: "event" };
