// The workspace page's read, signed (ledger #4577). A navigation carries the session cookie and no
// proof of possession, which a workspace read needs (`Gonk-Proof`, ledger #4543), so the page holds
// a note where the workspace goes and this asks for it, signed, the way the Dashboard's Cache tab
// does (`web/gonk.js`). Saving from the page waits on ikigai-ui's host fetch hook (ledger #4771).
(function () {
  "use strict";
  var note = document.querySelector("[data-workspace-pending]");
  if (!note) return;
  var at = location.pathname.indexOf("/workspace/");
  if (at < 0) return;
  var href = location.pathname.slice(0, at) + "/workspace-region/resource/" + location.pathname.slice(at + 11) + location.search;

  function b64(buffer) {
    var s = "";
    new Uint8Array(buffer).forEach(function (b) { s += String.fromCharCode(b); });
    return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }
  function key() {
    return new Promise(function (resolve, reject) {
      var open = indexedDB.open("gonk-proof", 1);
      open.onupgradeneeded = function () { open.result.createObjectStore("keys"); };
      open.onerror = function () { reject(open.error); };
      open.onsuccess = function () {
        var req = open.result.transaction("keys", "readonly").objectStore("keys").get("session");
        req.onsuccess = function () { resolve(req.result); };
        req.onerror = function () { reject(req.error); };
      };
    });
  }
  function proof(path) {
    return key().then(function (k) {
      if (!k) return null;
      return fetch("/auth/session", { cache: "no-store", credentials: "same-origin", headers: { Accept: "application/json" } })
        .then(function (r) { return r.ok ? r.json() : null; })
        .then(function (s) {
          if (!s || !s.proofNonce) return null;
          var time = Math.floor(Date.now() / 1000);
          var message = "gonk-proof-1\nGET\n" + path + "\n" + time + "\n" + s.proofNonce;
          return crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, k, new TextEncoder().encode(message))
            .then(function (sig) { return time + "." + s.proofNonce + "." + b64(sig); });
        });
    });
  }
  function say(text) {
    var p = document.createElement("p");
    p.className = "note";
    p.textContent = text;
    note.replaceWith(p);
  }
  proof(new URL(href, location.href).pathname)
    .catch(function () { return null; })
    .then(function (p) {
      var headers = { Accept: "text/html" };
      if (p) headers["Gonk-Proof"] = p;
      return fetch(href, { headers: headers, credentials: "same-origin" });
    })
    .then(function (res) {
      if (!res.ok) {
        say(res.status === 403
          ? "This workspace is not open to this sign-in. Sign in as its owner, or ask for a copy."
          : "This workspace could not be loaded (" + res.status + "). Reload the page to try again.");
        return;
      }
      return res.text().then(function (html) {
        var main = document.getElementById("main");
        var wait = document.getElementById("workspace-waiting");
        if (wait) wait.remove();
        var holder = document.createElement("div");
        holder.innerHTML = html;
        note.replaceWith(holder);
        if (window.htmx) window.htmx.process(holder);
        if (main) main.focus();
      });
    })
    .catch(function () { say("This workspace could not be loaded. Reload the page to try again."); });
})();
