// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/stalled_poll_4682.mjs [target/debug/ikigai-gonk]
//
// Ledger #4682, stage 3, over a scratch gonk and a virtual passkey, in real time (a poll is every
// 15 s): the Stalled claims poll `/rev/stalled` (1) after opening /dashboard and picking the tab,
// (2) after loading /dashboard/stalled, leaving for Agents and coming back; and a redraw (a write
// made elsewhere) keeps the panel's `role="tabpanel"`. Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import assert from "node:assert/strict";

const binary = Deno.args[0] ?? "target/debug/ikigai-gonk";
const port = 20000 + Math.floor(Math.random() * 20000);
const scratch = await Deno.makeTempDir({ prefix: "gonk-dashboard-tabs-" });
await Deno.mkdir(`${scratch}/config`);
await Deno.writeTextFile(`${scratch}/config/config.toml`, `gonk.port = ${port}\n`);
const homes = ["--config-home", `${scratch}/config`, "--data-home", `${scratch}/data`];
const server = new Deno.Command(binary, {
  args: [...homes, "--no-quic", "--no-backup"],
  stdout: "null",
  stderr: "null",
}).spawn();

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

const browser = await chromium.launch();
const failures = [];
const check = (ok, said) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${said}`);
  if (!ok) failures.push(said);
};
try {
  const base = `http://localhost:${port}`;
  for (let tries = 0;; tries++) {
    try {
      await (await fetch(`${base}/`)).body?.cancel();
      break;
    } catch (error) {
      if (tries >= 100) throw error;
      await sleep(100);
    }
  }
  const invited = await new Deno.Command(binary, {
    args: ["passkey", "invite", "keyboard", "--ledger", "default=delete", ...homes],
  }).output();
  const said = new TextDecoder().decode(invited.stdout);
  assert.ok(invited.success, said + new TextDecoder().decode(invited.stderr));
  const invite = said.match(/http:\/\/\S*#invite=\S+/)[0];

  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error" && !/status of (304|403)|ERR_FAILED/.test(message.text())) {
      errors.push(message.text());
    }
  });
  const cdp = await context.newCDPSession(page);
  await cdp.send("WebAuthn.enable");
  await cdp.send("WebAuthn.addVirtualAuthenticator", {
    options: {
      protocol: "ctap2",
      transport: "internal",
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });
  await page.goto(invite);
  await page.fill("#enrol-label", "keyboard");
  await page.locator("#enrol-form button[type=submit]").click();
  await page.locator("#status .flash.ok").waitFor();
  await page.locator("#auth-login").click();
  await page.locator("#auth-who").waitFor();

  const writer = await context.newPage();
  const act = async (fields) => {
    await writer.goto(`${base}/l/default`);
    const status = await writer.evaluate(async (fields) => {
      // A write carries a proof of possession (ledger #4543), as web/gonk.js signs one for htmx:
      // the session's key from IndexedDB over the method, the path, the time and a nonce.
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
  await act({ _ledger: "default", _action: "append", content: "first sample" });
  await act({ _ledger: "default", _action: "append", content: "second sample" });
  await act({ _ledger: "default", _action: "claim", item: "1", content: "sample-agent" });

  // Every ask of the Stalled claims' token.
  const asks = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/rev/stalled") asks.push(Date.now());
  });
  const POLL_WAIT = 25_000;
  const polled = async (from, said) => {
    const deadline = Date.now() + POLL_WAIT;
    while (asks.length <= from && Date.now() < deadline) await sleep(250);
    check(asks.length > from, said);
  };
  const panel = page.locator("#dashboard-panel-stalled");

  // 1. /dashboard, then the Stalled tab: the usual path.
  await page.goto(`${base}/dashboard`);
  await page.getByRole("tablist", { name: "Dashboard views" }).waitFor();
  await page.getByRole("tab", { name: "Stalled claims" }).click();
  await page.waitForURL("**/dashboard/stalled");
  await panel.locator("*").first().waitFor();
  await polled(0, "opening /dashboard and picking Stalled starts the token poll");

  // 2. Loaded at /dashboard/stalled, away to Agents and back: the poll comes back.
  await page.goto(`${base}/dashboard/stalled`);
  await page.getByRole("tablist", { name: "Dashboard views" }).waitFor();
  await page.getByRole("tab", { name: "Agents" }).click();
  await page.waitForURL("**/dashboard/agents");
  await page.getByRole("tab", { name: "Stalled claims" }).click();
  await page.waitForURL("**/dashboard/stalled");
  const before = asks.length;
  await polled(before, "away to Agents and back to Stalled, the token poll is running");

  // 3. A write made elsewhere redraws the panel, and it is still a tab panel.
  await act({ _ledger: "default", _action: "append", content: "filed while Stalled was open" });
  const deadline = Date.now() + POLL_WAIT + 15_000;
  let redrawn = false;
  while (Date.now() < deadline && !redrawn) {
    redrawn = (await page.locator("#status").innerText()).includes("This page was updated.");
    if (!redrawn) await sleep(500);
  }
  check(redrawn, "a write elsewhere redraws the Stalled panel and says so");
  check(
    await panel.getAttribute("role") === "tabpanel" &&
      await page.getByRole("tab", { name: "Stalled claims" }).getAttribute("aria-controls") ===
        "dashboard-panel-stalled",
    "the redrawn panel is still the tab's tabpanel",
  );

  check(errors.length === 0, `no page or console error: ${errors.join(" | ")}`);
  console.log(`Chromium ${browser.version()}`);
} finally {
  await browser.close();
  server.kill("SIGTERM");
  await server.status;
  await Deno.remove(scratch, { recursive: true }).catch(() => {});
}
if (failures.length) {
  console.error(`${failures.length} failed:\n${failures.join("\n")}`);
  Deno.exit(1);
}
