// The page, served by Vite in development: an uncaught TypeError in a click handler's helper.
function unread(folder) {
  return folder.messages.filter((m) => !m.read).length;
}

document.getElementById("app").textContent = "Inbox";
setTimeout(() => {
  document.getElementById("app").textContent = `Unread: ${unread({ name: "inbox" })}`;
}, 300);
