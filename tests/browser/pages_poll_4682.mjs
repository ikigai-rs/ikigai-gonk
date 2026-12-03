// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/pages_poll_4682.mjs [target/debug/ikigai-gonk]
//
// Ledger #4682, groups 2 to 5, over a scratch gonk, a scratch repository and a virtual passkey,
// in real time (a poll is every 15 s):
//
// 1. the ledger page's facet counts are asked again when a write elsewhere redraws the list: the
//    new label shows, "This page was updated." is said once and the counts' own arrival is not
//    said again, and focus does not move;
// 2. a redraw is HELD while text is typed in the search field, said once, and delivered when the
//    field is cleared and left;
// 3. the Harness page redraws when a firing is appended to the repository's firing segment;
// 4. a repository's tree view redraws when a file is added, and a file view whose file did not
//    change is NOT redrawn when another file in the same root changes.
//
// Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import assert from "node:assert/strict";

const binary = Deno.args[0] ?? "target/debug/ikigai-gonk";
const port = 20000 + Math.floor(Math.random() * 20000);
const scratch = await Deno.makeTempDir({ prefix: "gonk-pages-poll-" });
const repo = `${scratch}/repo`;
await Deno.mkdir(`${repo}/.gonk/harness`, { recursive: true });
await Deno.mkdir(`${repo}/.gonk/state/harness`, { recursive: true });
await Deno.writeTextFile(`${repo}/.gitignore`, "/.gonk/state/\n");
await Deno.writeTextFile(`${repo}/README.md`, "# Demo\n\nA scratch repository.\n");
await Deno.writeTextFile(`${repo}/notes.txt`, "first\n");
await Deno.writeTextFile(
  `${repo}/.gonk/harness/harness.ttl`,
  `@prefix harness: <https://ikigai-rs.dev/ns/harness#> .
@prefix rdfs:    <http://www.w3.org/2000/01/rdf-schema#> .
@prefix ctl:     <urn:iki:harness:demo:control:> .

ctl:require-claim a harness:Control ;
    rdfs:label "hook: no claim, no write" ;
    harness:outcome harness:refuse .
`,
);
const SEGMENT = "# ikigai-log v1\n@prefix harness: <https://ikigai-rs.dev/ns/harness#> .\n" +
  "@prefix log:     <https://ikigai-rs.dev/ns/log#> .\n" +
  "@name     urn:log:harness:tree-demo\n@instance urn:iki:harness:tree:demo\n" +
  "@level    log:info\n@started  2026-11-01T00:00:00.000Z\n@prev     genesis\n\n";
await Deno.writeTextFile(`${repo}/.gonk/state/harness/firings.log`, SEGMENT);
await Deno.mkdir(`${scratch}/config`);
await Deno.writeTextFile(
  `${scratch}/config/config.toml`,
  `gonk.port = ${port}\ngonk.browse.root = "demo=${repo}"\n`,
);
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
// One poll (15 s), the redraw's fetch, and slack.
const POLL_WAIT = 40_000;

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
    args: ["passkey", "invite", "keyboard", "--ledger", "default=delete", "--browse", "read", ...homes],
  }).output();
  const said = new TextDecoder().decode(invited.stdout);
  assert.ok(invited.success, said + new TextDecoder().decode(invited.stderr));
  const invite = said.match(/http:\/\/\S*#invite=\S+/)[0];

  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error" && !/status of (304|403|404)|ERR_FAILED/.test(message.text())) {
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

  // Writes made elsewhere: another tab of the same person, as another browser or the CLI would.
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
  const said_ = async (text) => (await page.locator("#status").innerText()).split(text).length - 1;
  const until = async (test, ms = POLL_WAIT) => {
    const deadline = Date.now() + ms;
    while (Date.now() < deadline) {
      if (await test()) return true;
      await sleep(400);
    }
    return await test();
  };
  // How long the page's token poll takes to see a write: one ask after it, at most.
  const tokenAsks = [];
  page.on("request", (request) => {
    if (
      new URL(request.url()).pathname.startsWith("/rev/") || /\/l\/default\/rev$/.test(new URL(request.url()).pathname)
    ) {
      tokenAsks.push(new URL(request.url()).pathname + new URL(request.url()).search);
    }
  });

  // 3. The Harness page: a firing appended to the git-ignored segment.
  await page.goto(`${base}/harness`);
  await page.locator("#harness").waitFor();
  await until(async () => tokenAsks.some((a) => a.startsWith("/rev/harness")), 5_000);
  await sleep(500);
  const harnessBefore = await page.locator("#harness").innerText();
  const now = new Date().toISOString().replace(/\.\d+Z$/, ".000Z");
  await Deno.writeTextFile(
    `${repo}/.gonk/state/harness/firings.log`,
    SEGMENT + `${now} harness:Refusal urn:iki:harness:demo:control:require-claim seq=1 cmd=sha256:00\n`,
  );
  check(await until(async () => (await said_("This page was updated.")) >= 1), "a firing redraws the Harness page");
  check((await page.locator("#harness").innerText()) !== harnessBefore, "and what it shows changed");

  // 4. A repository's tree, and an unchanged file.
  await page.goto(`${base}/browse/urn:repo:demo:tree`);
  await page.locator("#browse[data-view-url]").waitFor();
  await until(async () => tokenAsks.some((a) => a.startsWith("/rev/browse?root=demo")), 5_000);
  await sleep(1_000);
  await Deno.writeTextFile(`${repo}/added-elsewhere.txt`, "new\n");
  check(
    await until(async () => (await page.locator("#browse").innerText()).includes("added-elsewhere.txt")),
    "a file added in the repository shows in its open tree",
  );
  check(await said_("This page was updated.") === 1, "and the tree's redraw is said once");

  await page.goto(`${base}/browse/urn:repo:demo:file:README.md`);
  await page.locator("#browse[data-view-url]").waitFor();
  const asked = tokenAsks.length;
  await until(async () => tokenAsks.length > asked, 5_000);
  await sleep(1_000);
  await Deno.writeTextFile(`${repo}/notes.txt`, "second\n");
  const askedAfter = tokenAsks.length;
  // Two asks after the change: the epoch has moved and the view has been compared.
  await until(async () => tokenAsks.length >= askedAfter + 2, POLL_WAIT);
  await sleep(2_000);
  check(await said_("This page was updated.") === 0, "a change to another file does not redraw an unchanged file view");

  // 1 and 2: writes through `/act` from a signed-in tab, each with its proof of possession.
  try {
    await act({ _ledger: "default", _action: "append", content: "first sample" });
    await act({ _ledger: "default", _action: "append", content: "second sample" });
    await act({ _ledger: "default", _action: "label", item: "1", content: "alpha" });

    // 1. The facet counts on the ledger page.
    await page.goto(`${base}/l/default`);
    await page.locator("#listing-facet[data-loaded]").waitFor();
    check((await page.locator("#listing-facet").innerText()).includes("alpha"), "the counts load with the page");
    // The baseline: the first token answer.
    await until(async () => tokenAsks.some((a) => a === "/l/default/rev"), 5_000);
    const loadedSaid = await said_("Labels and priority counts loaded.");
    await act({ _ledger: "default", _action: "label", item: "2", content: "beta" });
    check(
      await until(async () => (await said_("This page was updated.")) >= 1),
      "a label made elsewhere redraws the ledger page",
    );
    check(
      await until(
        async () => (await page.locator("#listing-facet[data-loaded]").innerText().catch(() => "")).includes("beta"),
        10_000,
      ),
      "the facet counts are asked again and show the new label",
    );
    check(await said_("This page was updated.") === 1, "the redraw is said once");
    check(
      await said_("Labels and priority counts loaded.") === loadedSaid,
      "the counts' arrival after a redraw is not said a second time",
    );
    check(await page.evaluate(() => document.activeElement === document.body), "the redraw did not move focus");

    // 2. The mid-decision hold: text typed in the search field.
    await page.fill("#search-text", "sampl");
    const updatedBefore = await said_("This page was updated.");
    await act({ _ledger: "default", _action: "append", content: "filed while typing" });
    check(
      await until(async () => (await said_("New changes to this page are waiting.")) >= 1),
      "a write elsewhere while text is typed is held, and said",
    );
    check(await said_("This page was updated.") === updatedBefore, "nothing was redrawn over the typed text");
    check(await page.inputValue("#search-text") === "sampl", "the typed text is still there");
    await page.fill("#search-text", "");
    await page.locator("#search-text").blur();
    check(
      await until(async () => (await said_("This page was updated.")) > updatedBefore, 10_000),
      "the held redraw is delivered once the field is cleared and left",
    );
    check(
      (await page.locator("#ledger").innerText()).includes("filed while typing"),
      "and it shows the item filed elsewhere",
    );
    check(await said_("New changes to this page are waiting.") === 1, "the hold was said once");
  } catch (error) {
    check(false, `the ledger page's checks could not run: ${String(error.message || error).slice(0, 300)}`);
  }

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
