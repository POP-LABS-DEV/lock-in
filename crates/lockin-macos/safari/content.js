const host = location.hostname.toLowerCase();
browser.runtime.sendMessage({ type: "hello" }).catch(() => {});
browser.runtime.sendMessage({ type: "check", host }).then((result) => {
  if (!result || !result.blocked) return;
  const page = document.createElement("html");
  const body = document.createElement("body");
  body.style.cssText = "font: 16px -apple-system; padding: 48px; background:#111; color:#eee";
  const heading = document.createElement("h1");
  heading.textContent = "Blocked by Lock-In";
  const reason = document.createElement("p");
  reason.textContent = result.reason || "This site is blocked.";
  const hint = document.createElement("p");
  hint.textContent = "Open Lock-In for the rule that blocked this page.";
  body.appendChild(heading);
  body.appendChild(reason);
  body.appendChild(hint);
  page.appendChild(body);
  document.replaceChild(page, document.documentElement);
});
