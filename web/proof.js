// The session's proof of possession (ledger #4543), one copy for every page that signs: gonk's own
// pages (`web/gonk.js`) and the workspace page (`web/workspace.js`, ledger #4577) load this first.
//
// The cookie alone only READS. At each sign-in the page makes a NON-extractable ECDSA P-256 key,
// keeps it in IndexedDB (a CryptoKey is stored as itself: its private half never leaves the
// browser) and sends the public half as `proofKey`. A write, and a read that needs the session's
// proof, carries a `Gonk-Proof` header: a signature over the method, the path, the time and a
// nonce the server issued in /auth/session, spent by that one request.
(function () {
  "use strict";
  const DB = "gonk-proof";

  function b64(buffer) {
    const bytes = new Uint8Array(buffer);
    let s = "";
    for (let i = 0; i < bytes.length; i++) s += String.fromCharCode(bytes[i]);
    return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  // `act` on the key store in a transaction of `mode`; resolves with its request's result.
  function store(mode, act) {
    return new Promise((resolve, reject) => {
      const open = indexedDB.open(DB, 1);
      open.onupgradeneeded = () => open.result.createObjectStore("keys");
      open.onerror = () => reject(open.error);
      open.onsuccess = () => {
        const tx = open.result.transaction("keys", mode);
        const req = act(tx.objectStore("keys"));
        tx.oncomplete = () => resolve(req && req.result);
        tx.onerror = () => reject(tx.error);
      };
    });
  }

  // A new session key, kept; its public half, base64url, for the sign-in to bind.
  async function newKey() {
    const pair = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, false, ["sign"]);
    await store("readwrite", (keys) => keys.put(pair.privateKey, "session"));
    return b64(await crypto.subtle.exportKey("raw", pair.publicKey));
  }

  // The `Gonk-Proof` value for `method` to `path`, or null with no key or no session.
  async function header(method, path) {
    const key = await store("readonly", (keys) => keys.get("session"));
    if (!key) return null;
    const res = await fetch("/auth/session", { cache: "no-store", credentials: "same-origin", headers: { Accept: "application/json" } });
    if (!res.ok) return null;
    const nonce = (await res.json()).proofNonce;
    if (!nonce) return null;
    const time = Math.floor(Date.now() / 1000);
    const message = "gonk-proof-1\n" + method.toUpperCase() + "\n" + path + "\n" + time + "\n" + nonce;
    const sig = await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key, new TextEncoder().encode(message));
    return time + "." + nonce + "." + b64(sig);
  }

  window.gonkProof = Object.freeze({ b64, store, newKey, header });
})();
