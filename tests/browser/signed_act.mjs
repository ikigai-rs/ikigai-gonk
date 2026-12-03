// A write through `/act` from a signed-in tab, for the browser tests that write.
//
// Since ledger #4543 a session's cookie alone only reads: a write carries a proof of possession,
// the `Gonk-Proof` header, as web/gonk.js signs one for htmx. Without it `/act` answers 403. This
// signs the way gonk.js does: the session's key from IndexedDB over the method, the path, the time
// and a nonce from `/auth/session`.
import assert from "node:assert/strict";

// `signedAct(writer, base)` gives `act(fields)`, which loads a ledger page in `writer` (a page in a
// signed-in context), posts `fields` to `/act` with its proof, and fails on any status of 400 or
// more, quoting the answer.
export function signedAct(writer, base) {
  return async (fields) => {
    await writer.goto(`${base}/l/default`);
    const status = await writer.evaluate(async (fields) => {
      const key = await new Promise((resolve, reject) => {
        const open = indexedDB.open("gonk-proof", 1);
        open.onupgradeneeded = () => open.result.createObjectStore("keys");
        open.onerror = () => reject(open.error);
        open.onsuccess = () => {
          const req = open.result.transaction("keys", "readonly").objectStore("keys").get("session");
          req.onsuccess = () => resolve(req.result);
          req.onerror = () => reject(req.error);
        };
      });
      const session = await fetch("/auth/session", { cache: "no-store", headers: { Accept: "application/json" } });
      const nonce = (await session.json()).proofNonce;
      const time = Math.floor(Date.now() / 1000);
      const message = `gonk-proof-1\nPOST\n/act\n${time}\n${nonce}`;
      const sig = new Uint8Array(
        await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key, new TextEncoder().encode(message)),
      );
      const b64 = btoa(String.fromCharCode(...sig)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
      const response = await fetch("/act", {
        method: "POST",
        headers: {
          "Content-Type": "application/x-www-form-urlencoded",
          "HX-Request": "true",
          "Gonk-Proof": `${time}.${nonce}.${b64}`,
        },
        body: new URLSearchParams(fields).toString(),
      });
      return response.status < 400 ? response.status : `${response.status} ${await response.text()}`;
    }, fields);
    assert.ok(typeof status === "number", `the write answered ${status}: ${JSON.stringify(fields)}`);
  };
}
