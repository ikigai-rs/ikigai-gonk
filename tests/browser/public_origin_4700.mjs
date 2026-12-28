// Ledger #4700: with `gonk.http.public_origin` set (ledger #4367) the server runs passkey
// ceremonies at the public origin's relying party, but the page gated sign-in on the literal
// `localhost`: at the public origin it showed "Passkeys need localhost" and wired neither the
// sign-in nor the `#invite=` panel. The page now asks the server which site it is served as
// (GET /auth/site) and gates on that; on the local port it gates as before.
//
// deno run -A tests/browser/public_origin_4700.mjs
//
// The page's own script (web/gonk.js) over a fixture header with gonk's ids, the /auth endpoints
// answered by the route below as each listener answers them (tests/public_origin_4367.rs holds
// the server's half), and navigator.credentials stubbed: the system passkey sheet is the
// operating system's, not the page's.
import { chromium } from "npm:playwright@1.64.0";
import assert from "node:assert/strict";

const gonk = await Deno.readTextFile(new URL("../../web/gonk.js", import.meta.url));
// The proof client gonk.js uses, loaded before it as gonk's pages load it (ledger #4577).
const proof = await Deno.readTextFile(new URL("../../web/proof.js", import.meta.url));
const PAGE = `<!doctype html><html lang="en"><head><title>gonk</title>
<script src="/proof.js" defer></script><script src="/gonk.js" defer></script></head><body>
<header><div id="auth" class="auth">
  <span id="auth-who" class="who" hidden="hidden"></span>
  <button id="auth-login" type="button" hidden="hidden">Sign in with passkey</button>
  <button id="auth-logout" type="button" hidden="hidden">Sign out on all devices</button>
  <a id="auth-localhost" class="note" hidden="hidden">Passkeys need localhost</a>
</div></header>
<section id="enrol" hidden="hidden"><form id="enrol-form">
  <label for="enrol-label">Label</label><input id="enrol-label" type="text"/>
  <button type="submit">Create passkey</button>
</form></section>
<div id="status" role="status" aria-live="polite"></div>
<main id="main"><h1>Ledger</h1></main></body></html>`;

const PUBLIC = "https://box.tail1.ts.net";
const LOCAL = "http://localhost:9";
// What each listener answers GET /auth/site with (src/web.rs, PasskeyDoor).
const SITES = {
  [PUBLIC]: { rpId: "box.tail1.ts.net", origin: PUBLIC },
  [LOCAL]: { rpId: "localhost", origin: LOCAL },
  "http://127.0.0.1:9": { rpId: "localhost", origin: LOCAL },
};
const sessionOf = (headers) => /(?:^|;\s*)gonk_session=([^;]*)/.exec(headers.cookie ?? "")?.[1] ?? "";

const browser = await chromium.launch();
let failures = 0;
const check = async (name, fn) => {
  try {
    await fn();
    console.log("ok  ", name);
  } catch (e) {
    failures++;
    console.log("FAIL", name, "\n", e.message);
  }
};

async function open(origin, hash = "") {
  const context = await browser.newContext();
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  const calls = [];
  await page.addInitScript(() => {
    window.PublicKeyCredential = function () {};
    window.created = [];
    window.asked = [];
    navigator.credentials.create = async (options) => {
      window.created.push({ rp: options.publicKey.rp, name: options.publicKey.user.name });
      return {
        id: "bmV3",
        response: {
          getPublicKey: () => new Uint8Array([1, 2, 3]).buffer,
          clientDataJSON: new Uint8Array([4]).buffer,
        },
      };
    };
    navigator.credentials.get = async (options) => {
      window.asked.push(options.publicKey.rpId);
      return {
        id: "bmV3",
        response: {
          authenticatorData: new Uint8Array([5]).buffer,
          clientDataJSON: new Uint8Array([6]).buffer,
          signature: new Uint8Array([7]).buffer,
          userHandle: new Uint8Array([1]).buffer,
        },
      };
    };
  });
  const site = SITES[origin];
  const secure = origin.startsWith("https:") ? "; Secure" : "";
  await page.route(origin + "/**", async (route) => {
    const req = route.request();
    const path = new URL(req.url()).pathname;
    const token = sessionOf(await req.allHeaders());
    calls.push({ path, method: req.method() });
    const json = (status, value, headers = {}) =>
      route.fulfill({ status, contentType: "application/json", headers, body: JSON.stringify(value) });
    switch (path) {
      case "/proof.js":
        return route.fulfill({ contentType: "text/javascript", body: proof });
      case "/gonk.js":
        return route.fulfill({ contentType: "text/javascript; charset=utf-8", body: gonk });
      case "/auth/site":
        if (req.method() !== "GET") return route.fulfill({ status: 405, body: "a GET only" });
        return json(200, site);
      case "/auth/session":
        return json(200, token === "tok" ? { label: "phone", grant: "writer", scopes: [], seconds: 60 } : {});
      case "/auth/register-options":
        return json(200, { challenge: "Y2hhbGxlbmdl", rpId: site.rpId, grant: "writer" });
      case "/auth/register":
        return json(200, { label: JSON.parse(req.postData()).label, grant: "writer" });
      case "/auth/login-options":
        return json(200, { challenge: "Y2hhbGxlbmdl", rpId: site.rpId });
      case "/auth/login":
        return json(200, { seconds: 60, label: "phone", grant: "writer" }, {
          "Set-Cookie": `gonk_session=tok; Path=/; HttpOnly; SameSite=Strict; Max-Age=60${secure}`,
        });
      default:
        return route.fulfill({ contentType: "text/html", body: PAGE });
    }
  });
  await page.goto(origin + "/l/default" + hash);
  await page.waitForFunction(
    () => !document.getElementById("auth-login").hidden || !document.getElementById("auth-localhost").hidden,
  );
  await page.waitForLoadState("load");
  return { context, page, calls, errors };
}

const shown = (page, id) => page.evaluate((id) => !document.getElementById(id).hidden, id);

await check("at the public origin an invite enrolls and the passkey signs in there", async () => {
  const { context, page, errors } = await open(PUBLIC, "#invite=abc");
  assert.equal(await shown(page, "auth-localhost"), false, "no localhost note at the public origin");
  assert.equal(await shown(page, "enrol"), true, "the invite panel opens");
  await page.fill("#enrol-label", "phone");
  await page.click("#enrol-form button");
  await page.waitForFunction(() => /Passkey created|Could not/.test(document.getElementById("status").textContent));
  assert.match(await page.textContent("#status"), /Passkey created for phone \(grant writer\)/);
  const created = await page.evaluate(() => window.created);
  assert.deepEqual(created, [{ rp: { id: "box.tail1.ts.net", name: "gonk" }, name: "phone @ box.tail1.ts.net" }]);
  assert.equal(await page.evaluate(() => document.activeElement.id), "auth-login", "focus is on Sign in");
  const reloaded = page.waitForEvent("load");
  await page.click("#auth-login");
  await reloaded;
  await page.waitForFunction(() => !document.getElementById("auth-who").hidden);
  // Ledger #5298: the short block, read in full, shown short.
  assert.equal(await page.textContent("#auth-who"), "Signed in as phone, grant writer");
  assert.equal(await page.textContent("#auth-who .who-name"), "phone");
  assert.equal(await page.textContent("#auth-who .who-grant"), "grant writer");
  const cookies = await context.cookies();
  assert.ok(cookies.some((c) => c.name === "gonk_session" && c.secure && c.httpOnly), "a Secure session cookie");
  assert.deepEqual(errors, []);
  await context.close();
});

await check("at the public origin a sign-in asks the public relying party", async () => {
  const { context, page, errors } = await open(PUBLIC);
  assert.equal(await shown(page, "auth-localhost"), false);
  await page.evaluate(() => {
    // Hold the reload so the stub's record survives to be read.
    window.got = new Promise((resolve) => {
      const real = navigator.credentials.get;
      navigator.credentials.get = async (o) => {
        resolve(o.publicKey.rpId);
        await new Promise(() => {});
        return real(o);
      };
    });
  });
  await page.click("#auth-login");
  assert.equal(await page.evaluate(() => window.got), "box.tail1.ts.net");
  assert.deepEqual(errors, []);
  await context.close();
});

await check("the local port at localhost signs in at localhost, asking nothing new", async () => {
  const { context, page, calls, errors } = await open(LOCAL, "#invite=abc");
  assert.equal(await shown(page, "auth-localhost"), false);
  assert.equal(await shown(page, "enrol"), true);
  assert.ok(!calls.some((c) => c.path === "/auth/site"), "at localhost the page asks no site");
  await page.fill("#enrol-label", "laptop");
  await page.click("#enrol-form button");
  await page.waitForFunction(() => /Passkey created|Could not/.test(document.getElementById("status").textContent));
  assert.deepEqual(await page.evaluate(() => window.created.map((c) => c.rp.id)), ["localhost"]);
  assert.deepEqual(errors, []);
  await context.close();
});

await check("the local port at 127.0.0.1 still gates on localhost", async () => {
  const { context, page, calls, errors } = await open("http://127.0.0.1:9", "#invite=abc");
  assert.equal(await shown(page, "auth-localhost"), true, "the localhost note");
  assert.equal(await page.textContent("#auth-localhost"), "Passkeys need localhost");
  assert.equal(await page.getAttribute("#auth-localhost", "href"), "http://localhost:9/l/default#invite=abc");
  assert.equal(await shown(page, "auth-login"), false, "no sign-in");
  assert.equal(await shown(page, "enrol"), false, "no invite panel");
  assert.ok(!calls.some((c) => c.path.startsWith("/auth/")), "no ceremony, and no new request over http");
  assert.deepEqual(errors, []);
  await context.close();
});

await browser.close();
if (failures) {
  console.log(`${failures} failed`);
  Deno.exit(1);
}
console.log("all passed");
