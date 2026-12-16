// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/workspace_read_only_4769.mjs [target/debug/ikigai-gonk]
//
// Ledger #4769, over a scratch gonk and a virtual passkey: a person invited only to READ opens a
// workspace page. Saved workspaces are for writers only (ledger #3960), so the page says, in plain
// words, that saving workspaces needs write access and who can give it; the sentence is announced
// in the shell's status region (`#status`, role=status); the page offers no Save control and no
// form that posts to the workspace Sink; and it names no `urn:cap:` token. A writer still sees
// "Save layout". axe on the read-only page in the light, dark and high-contrast themes. Exits
// non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import { AxeBuilder } from "npm:@axe-core/playwright@4.13.0";
import assert from "node:assert/strict";

const binary = Deno.args[0] ?? "target/debug/ikigai-gonk";
const port = 20000 + Math.floor(Math.random() * 20000);
const scratch = await Deno.makeTempDir({ prefix: "gonk-workspace-4769-" });
await Deno.mkdir(`${scratch}/config`);
await Deno.writeTextFile(`${scratch}/config/config.toml`, `gonk.port = ${port}\n`);
const homes = ["--config-home", `${scratch}/config`, "--data-home", `${scratch}/data`];
const server = new Deno.Command(binary, {
  args: [...homes, "--no-quic", "--no-backup"],
  stdout: "null",
  stderr: "null",
}).spawn();

const WORDS =
  "Saving workspaces needs write access. Ask the person who invited you to give you write access.";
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

// `--ledger {ledger}={authority}`. A read-only invite names a ledger outside `gonk.http.ledger`:
// the anonymous loopback caller already reads `default`, so the CLI refuses a grant that adds
// nothing.
async function inviteFor(name, ledger, authority) {
  const invited = await new Deno.Command(binary, {
    args: ["passkey", "invite", name, "--ledger", `${ledger}=${authority}`, ...homes],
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

// The signed-in person's workspace `item`: its IRI, and with `label` saved there first (signed).
async function ownWorkspace(page, base, label) {
  await page.goto(`${base}/l/default`);
  return await page.evaluate(async ([body, save]) => {
    const session = await (await fetch("/auth/session", { cache: "no-store", headers: { Accept: "application/json" } })).json();
    const ws = `urn:iki:ui:workspace:person:${session.person.iri}:name:item`;
    if (!save) return ws;
    const path = `/workspace-sink/resource/${ws}`;
    const proof = await window.gonkProof.header("POST", path);
    const res = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json", "Gonk-Proof": proof },
      body,
    });
    if (!res.ok) throw new Error(`save: ${res.status} ${await res.text()}`);
    return ws;
  }, [atom(label), !!label]);
}

const saveControls = (page) =>
  page.locator("form[action*='workspace-sink'], button:has-text('Save'), input[type=submit][value^='Save']").count();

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

  const carol = await signedIn(await inviteFor("carol", "notes", "read"), "carol");
  const alice = await signedIn(await inviteFor("alice", "default", "write"), "alice");
  const page = carol.page;
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const mine = await ownWorkspace(page, base, null);

  // ★ The read-only session's own workspace page: the plain sentence, announced, and no Save.
  const answer = await page.goto(`${base}/workspace/${mine}`);
  check(answer.status() === 200, `the navigation answers ${answer.status()}`);
  const said = await textOf(page.locator("main [data-workspace-read-only]"));
  check(said === WORDS, `the page says it plainly: "${said}"`);
  await page.waitForFunction(
    (words) => document.getElementById("status")?.textContent === words,
    WORDS,
    { timeout: 5000 },
  ).catch(() => {});
  const status = page.locator("#status");
  const announced = await status.textContent({ timeout: 5000 }).catch(() => "");
  check(announced === WORDS, `#status announces it: "${announced}"`);
  check(
    (await status.getAttribute("role")) === "status" && (await status.getAttribute("aria-live")) === "polite",
    "#status is a polite status region",
  );
  check(await saveControls(page) === 0, "no Save control and no form to the Sink");
  check(!(await textOf(page.locator("body"))).includes("urn:cap:"), "no capability token on the page");
  const focused = await page.evaluate(() => document.activeElement && document.activeElement.tagName);
  check(focused === "BODY", `focus did not move on load (${focused})`);

  // ★ A save the page's script might post: refused in the same words.
  const refused = await page.evaluate(async (ws) => {
    const path = `/workspace-sink/resource/${ws}`;
    const proof = await window.gonkProof.header("POST", path);
    const res = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded", "Gonk-Proof": proof },
      body: "label=Mine",
    });
    return [res.status, await res.text()];
  }, `${mine}:copy`);
  check(refused[0] === 403 && refused[1].includes(WORDS) && !refused[1].includes("urn:cap:"),
    `a signed save is refused plainly: ${refused[0]} ${refused[1].slice(0, 200)}`);

  // axe on the read-only page, in each theme.
  for (const theme of ["light", "dark", "high-contrast"]) {
    await page.goto(`${base}/workspace/${mine}?theme=${theme}`);
    await page.locator("[data-workspace-read-only]").waitFor({ timeout: 5000 }).catch(() => {});
    const { violations } = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    check(
      violations.length === 0,
      `axe read-only /workspace ${theme}: ${violations.map((v) => `${v.id} (${v.nodes[0].target})`).join(", ") || "clean"}`,
    );
  }

  // ★ A writer still sees Save, and no read-only sentence.
  const ws = await ownWorkspace(alice.page, base, "Alice desk");
  await alice.page.goto(`${base}/workspace/${ws}`);
  await alice.page.getByText("Second pane").first().waitFor({ timeout: 15000 }).catch(() => {});
  const save = await alice.page.getByRole("button", { name: "Save layout" }).count();
  check(save === 1, `the writer sees Save layout (${save})`);
  check(await alice.page.locator("[data-workspace-read-only]").count() === 0, "and no read-only sentence");

  check(errors.length === 0, `no page errors: ${errors.join("; ")}`);
} finally {
  await browser.close();
  try { server.kill(); } catch (_) { /* it already stopped, and the run says why */ }
  await server.status;
  await Deno.remove(scratch, { recursive: true }).catch(() => {});
}
console.log(failures.length ? `${failures.length} FAILED` : "all passed");
Deno.exit(failures.length ? 1 : 0);
