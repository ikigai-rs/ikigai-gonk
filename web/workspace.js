// The workspace page's read, signed (ledger #4577). A navigation carries the session cookie and no
// proof of possession, which a workspace read needs (`Gonk-Proof`, ledger #4543), so the page holds
// a note where the workspace goes and this asks for it, signed by the shared client in
// `web/proof.js` (loaded first), the way the Dashboard's Cache tab does. Focus stays where it is,
// as on the Cache tab; the title becomes the workspace's; a failure is said in the status region.
// Saving from the page waits on ikigai-ui's host fetch hook (ledger #4771).
// A session that can only read is told so in plain words, which this says in the status region
// (ledger #4769); the screen it is sent has no Save control.
(function () {
  "use strict";
  // Say a read-only session's plain sentence (ledger #4769) in the shell's status region, which
  // announces it. The region is in the page from the start, so a change a moment after load is
  // announced, where text it held at load would not be.
  function announceReadOnly(root) {
    var plain = root.querySelector("[data-workspace-read-only]");
    var status = document.getElementById("status");
    if (!plain || !status) return;
    setTimeout(function () { status.textContent = plain.textContent; }, 150);
  }
  announceReadOnly(document);
  var note = document.querySelector("[data-workspace-pending]");
  if (!note || !window.gonkProof) return;
  var at = location.pathname.indexOf("/workspace/");
  if (at < 0) return;
  var href = location.pathname.slice(0, at) + "/workspace-region/resource/" +
    location.pathname.slice(at + "/workspace/".length) + location.search;

  // Say `text` where the note was, and in the shell's status region, which announces it.
  function say(text) {
    var p = document.createElement("p");
    p.className = "note";
    p.setAttribute("data-workspace-failed", "");
    p.textContent = text;
    note.replaceWith(p);
    var status = document.getElementById("status");
    if (status) status.textContent = text;
  }

  window.gonkProof.header("GET", new URL(href, location.href).pathname)
    .catch(function () { return null; })
    .then(function (proof) {
      var headers = { Accept: "text/html" };
      if (proof) headers["Gonk-Proof"] = proof;
      return fetch(href, { headers: headers, credentials: "same-origin" });
    })
    .then(function (res) {
      if (!res.ok) {
        say(res.status === 403
          ? "This workspace is not open to this sign-in. Sign in as its owner, or ask for a copy."
          : res.status === 404
            ? "There is no workspace at this address."
            : "This workspace could not be loaded (" + res.status + "). Reload the page to try again.");
        return;
      }
      return res.text().then(function (html) {
        var holder = document.createElement("div");
        holder.innerHTML = html;
        var title = holder.querySelector("template#workspace-title");
        if (title) {
          if (title.content.textContent.trim()) document.title = title.content.textContent.trim();
          title.remove();
        }
        var wait = document.getElementById("workspace-waiting");
        if (wait) wait.remove();
        note.replaceWith(holder);
        if (window.htmx) window.htmx.process(holder);
        announceReadOnly(holder);
      });
    })
    .catch(function () { say("This workspace could not be loaded. Reload the page to try again."); });
})();
