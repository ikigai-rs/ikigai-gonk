// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/workspace_page_4577.mjs [target/debug/ikigai-gonk]
//
// Ledger #4577, over a scratch gonk and a virtual passkey: a person saves a workspace (signed, with
// the shared proof client `web/proof.js`), then opens it at `/workspace/{iri}` through a
// NAVIGATION, which carries no proof of possession. The page draws ikigai-ui's shell with a note,
// and `web/workspace.js` asks for the workspace signed: the ask carries `Gonk-Proof`, the panes
// arrive, the title becomes the workspace's label, and focus does not move. The same ask with the
// cookie alone is refused, another person's workspace is refused by the server, and a workspace the
// script cannot load says so where it goes and in the status region. axe on the loaded page in the
// light, dark and high-contrast themes. Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import { AxeBuilder } from "npm:@axe-core/playwright@4.13.0";
import assert from "node:assert/strict";

const binary = Deno.args[0] ?? "target/debug/ikigai-gonk";
const port = 20000 + Math.floor(Math.random() * 20000);
const scratch = await Deno.makeTempDir({ prefix: "gonk-workspace-4577-" });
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
const textOf = (locator) => locator.innerText({ timeout: 5000 }).catch(() => "");
const check = (ok, said) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${said}`);
  if (!ok) failures.push(said);
};

async function signedIn(invite, label) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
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
  await page.fill("#enrol-label", label);
  await page.locator("#enrol-form button[type=submit]").click();
  await page.locator("#status .flash.ok").waitFor();
  await page.locator("#auth-login").click();
  await page.locator("#auth-who").waitFor();
  return { context, page };
}

async function inviteFor(name) {
  const invited = await new Deno.Command(binary, {
    args: ["passkey", "invite", name, "--ledger", "default=write", ...homes],
  }).output();
  const said = new TextDecoder().decode(invited.stdout);
  assert.ok(invited.success, said + new TextDecoder().decode(invited.stderr));
  return said.match(/http:\/\/\S*#invite=\S+/)[0];
}

const atom = (label) => JSON.stringify({
  label,
  layout: { split: "row", children: [{ share: 400, pane: "a" }, { share: 600, pane: "b" }] },
  panes: {
    a: { label: "First pane", content: "lens:contact-graph:resource:urn:iki:ui:example:graph:contact" },
    b: { label: "Second pane", content: "lens:contact-list:resource:urn:iki:ui:example:graph:contact" },
  },
});

// Save `label` as the signed-in person's workspace `item`, signed by `web/proof.js`; its IRI.
async function saveWorkspace(page, base, label) {
  await page.goto(`${base}/l/default`);
  return await page.evaluate(async (body) => {
    const session = await (await fetch("/auth/session", { cache: "no-store", headers: { Accept: "application/json" } })).json();
    const ws = `urn:iki:ui:workspace:person:${session.person.iri}:name:item`;
    const path = `/workspace-sink/resource/${ws}`;
    const proof = await window.gonkProof.header("POST", path);
    const res = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json", "Gonk-Proof": proof },
      body,
    });
    if (!res.ok) throw new Error(`save: ${res.status} ${await res.text()}`);
    return ws;
  }, atom(label));
}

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

  const alice = await signedIn(await inviteFor("alice"), "alice");
  const bob = await signedIn(await inviteFor("bob"), "bob");
  const page = alice.page;
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const ws = await saveWorkspace(page, base, "Alice desk");
  const bobs = await saveWorkspace(bob.page, base, "Bob desk");
  const asked = [];
  page.on("request", (r) => {
    const path = new URL(r.url()).pathname;
    if (path.startsWith("/workspace-region/")) asked.push({ path, proof: !!r.headers()["gonk-proof"] });
  });

  // ★ A navigation: the shell and a note, then the workspace, fetched signed.
  const answer = await page.goto(`${base}/workspace/${ws}`);
  check(answer.status() === 200, `the navigation answers ${answer.status()}`);
  const main = page.locator("main");
  await page.getByText("Second pane").first().waitFor({ timeout: 15000 }).catch(() => {});
  const shown = await textOf(main);
  check(shown.includes("First pane") && shown.includes("Second pane"), "the workspace's panes arrive");
  check(asked.some((a) => a.proof), `the region was asked for with a Gonk-Proof: ${JSON.stringify(asked)}`);
  check(await page.locator("[data-workspace-pending]").count() === 0, "the note is gone");
  const title = await page.title();
  check(title.includes("Alice desk"), `the title is the workspace's: "${title}"`);
  const focused = await page.evaluate(() => document.activeElement && document.activeElement.tagName);
  check(focused === "BODY", `focus did not move on load (${focused})`);

  // ★ The same ask with the cookie alone is refused.
  const bare = await page.evaluate(async (path) => (await fetch(path, { headers: { Accept: "text/html" } })).status, `/workspace-region/resource/${ws}`);
  check(bare === 403, `the cookie alone is refused: ${bare}`);

  // ★ Another person's workspace: refused by the server itself, and nothing of it shown.
  const refused = await page.goto(`${base}/workspace/${bobs}`);
  check(refused.status() === 403, `another person's workspace answers ${refused.status()}`);
  check(!(await textOf(page.locator("body"))).includes("Bob desk"), "and shows nothing of it");

  // ★ A workspace of one's own the script cannot load: said where it goes, and announced in the
  // shell's status region.
  await page.goto(`${base}/workspace/${ws.replace(/:name:item$/, ":name:missing")}`);
  await page.locator("[data-workspace-failed]").waitFor({ timeout: 15000 }).catch(() => {});
  const said = await textOf(page.locator("[data-workspace-failed]"));
  const status = await page.locator("#status").textContent({ timeout: 5000 }).catch(() => "");
  check(said.length > 0 && status === said, `the failure is said and announced: "${said}" / "${status}"`);

  // axe on the loaded workspace, in each theme.
  for (const theme of ["light", "dark", "high-contrast"]) {
    await page.goto(`${base}/workspace/${ws}?theme=${theme}`);
    // axe runs only on the loaded workspace: a load that times out fails here, never lets axe
    // check the waiting note in its place.
    const loaded = await page.getByText("Second pane").first().waitFor({ timeout: 15000 })
      .then(() => true, (error) => error);
    check(loaded === true, `the ${theme} workspace loads before axe runs: ${loaded}`);
    if (loaded !== true) continue;
    check(await page.locator("[data-workspace-pending]").count() === 0, `the ${theme} note is gone before axe runs`);
    const { violations } = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    check(
      violations.length === 0,
      `axe /workspace ${theme}: ${violations.map((v) => `${v.id} (${v.nodes[0].target})`).join(", ") || "clean"}`,
    );
  }

  check(errors.length === 0, `no page errors: ${errors.join("; ")}`);
} finally {
  await browser.close();
  try { server.kill(); } catch (_) { /* it already stopped, and the run says why */ }
  await server.status;
  await Deno.remove(scratch, { recursive: true }).catch(() => {});
}
console.log(failures.length ? `${failures.length} FAILED` : "all passed");
Deno.exit(failures.length ? 1 : 0);
