// Applies the host projection. This worker does not decide policy.
let projection = { hosts: [], revision: 0 };

function refresh() {
  return browser.runtime.sendNativeMessage("chrisalexanderpop.lockin.app.SafariExtension", {
    type: "projection",
  }).then((reply) => {
    if (reply && Array.isArray(reply.hosts)) {
      projection = reply;
    }
  }, () => {});
}

browser.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (message && message.type === "hello") {
    sendResponse({ ok: true, revision: projection.revision });
    return true;
  }
  if (message && message.type === "check") {
    const host = String(message.host || "").toLowerCase();
    const blocked = projection.hosts.some(
      (rule) => host === rule || host.endsWith("." + rule),
    );
    sendResponse({
      blocked,
      reason: blocked ? "Lock-In blocked this site." : "",
    });
    return true;
  }
  return false;
});

refresh();
