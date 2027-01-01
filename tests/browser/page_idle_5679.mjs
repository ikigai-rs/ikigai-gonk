// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/page_idle_5679.mjs [target/debug/ikigai-gonk]
//
// Ledger #5679: a page nobody changed stays as it is after it opens. Each live page is opened and
// left alone past its first revision answer. Its part must be the element it was, nothing may say
// "This page was updated.", and the page must not be read a second time.
//
// Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import assert from "node:assert/strict";
import { signedAct } from "./signed_act.mjs";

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
await Deno.mkdir(`${scratch}/config/gonk`, { recursive: true });
await Deno.writeTextFile(
  `${scratch}/config/gonk/display-rules.ttl`,
  `@prefix d: <urn:iki:gonk:display#> .
<urn:iki:gonk:display-rule:label:repo> a d:Rule; d:prefix "repo:"; d:group true .
`,
);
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
    args: ["passkey", "invite", "keyboard", "--ledger", "default=delete", "--browse", "read",
      "--scope", "urn:cap:store:read:graph:urn:iki:gonk:views:declaration", ...homes],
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

  const act = signedAct(await context.newPage(), base);
  await act({ _ledger: "default", _action: "append", content: "first sample" });
  await act({ _ledger: "default", _action: "label", item: "1", content: "repo:one" });

  const pages = [
    ["/l/default", "ledger"],
    ["/l/default/item/1", "item"],
    ["/l/default/lifecycle", "lifecycle"],
    ["/l/default/doctor", "doctor"],
    ["/l/default/facet?page=true", "listing-facet"],
    ["/l/default/group/label/cmVwbzpvbmU", "group-page"],
    ["/l", "ledgers-index"],
    ["/dashboard/stalled", "dashboard-panel-stalled"],
    ["/harness", "harness"],
    ["/harness/control/require-claim?root=demo", "harness"],
    ["/views", "views"],
    ["/inquiry/view/name/pending", "inquiry"],
    ["/browse", "roots"],
    ["/feed", "feeds"],
    ["/decision", "decision"],
  ];
  for (const [where, id] of pages) {
    let reads = 0;
    const count = (request) => {
      if (new URL(request.url()).pathname === new URL(where, base).pathname) reads++;
    };
    page.on("request", count);
    const asked = page.waitForResponse((res) => /\/rev(\/|$)/.test(new URL(res.url()).pathname));
    await page.goto(base + where);
    await page.evaluate((id) => {
      document.getElementById(id).drawnFirst = true;
    }, id);
    await asked;
    await page.waitForLoadState("networkidle");
    await sleep(500);
    const same = await page.evaluate((id) => document.getElementById(id).drawnFirst === true, id);
    const said = await page.locator("#status").innerText();
    check(same && !/was updated/.test(said), `${where}: nothing changed, so nothing is redrawn or said`);
    check(reads === 1, `${where}: read once (${reads})`);
    page.off("request", count);
  }
  // Exercise the missing-revision fallback against markup changed by the session
  // script. Let the first answer arrive only after the signed-out notice is hidden.
  await page.route("**/feed", async (route) => {
    const response = await route.fetch();
    const body = (await response.text()).replace(/ data-rev-at=(?:"[^"]*"|'[^']*')/, "");
    await route.fulfill({ response, body });
  }, { times: 1 });
  await page.route("**/rev/feed", async (route) => {
    await page.locator("#auth-who").waitFor();
    await route.continue();
  }, { times: 1 });
  const verified = page.waitForResponse((res) =>
    res.url() === base + "/feed" && res.request().resourceType() === "fetch"
  );
  await page.goto(base + "/feed");
  await verified;
  await page.waitForLoadState("networkidle");
  check(!/was updated/.test(await page.locator("#status").textContent()),
    "verifying the original feed ignores the script's sign-in changes");

  // Hold the first poll until sign-in has settled. The next read returns the real
  // server page, replacing the older content and its sign-in notice.
  let release;
  const ready = new Promise((resolve) => { release = resolve; });
  await page.route("**/feed", async (route) => {
    const response = await route.fetch();
    const body = (await response.text()).replace("</h1>", "</h1><p id='old-feed'>Earlier feed</p>");
    await route.fulfill({ response, body });
  }, { times: 1 });
  await page.route("**/rev/feed", async (route) => {
    await ready;
    const response = await route.fetch();
    const body = (await response.text()).replace('data-rev="', 'data-rev="changed-');
    await route.fulfill({ response, body });
  }, { times: 1 });
  await page.goto(base + "/feed");
  await page.locator("#old-feed").waitFor();
  await page.locator("#auth-who").waitFor();
  const out = page.locator("#feeds .signed-out");
  await out.waitFor({ state: "attached" });
  check(!(await out.isVisible()), "the signed-in reader starts with the sign-in sentence hidden");
  release();
  await page.locator("#old-feed").waitFor({ state: "detached" });
  check(!(await out.isVisible()), "a feed redraw keeps the sign-in sentence hidden");
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
  server.kill("SIGTERM");
  await server.status;
  await Deno.remove(scratch, { recursive: true });
}
if (failures.length) Deno.exit(1);
