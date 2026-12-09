// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/dashboard_cache_proof_4731.mjs [target/debug/ikigai-gonk]
//
// Ledger #4731, over a scratch gonk and a virtual passkey whose grant holds
// `urn:cap:kernel:inspect`: the operator opens the Dashboard's Cache tab through a NAVIGATION, as
// the gonk Book's capture does, and sees its three readouts, which keep polling; a switch to it from
// another tab loads it too. Since ledger #4543 a navigation carries no proof of possession, so the
// page draws a note and `web/gonk.js` asks for the panel and its parts signed, with the session key
// the page already holds for writes. The same asks with the cookie alone (a copied session cookie)
// are refused. Ledger #4739 adds the configured policy and bounds, plus axe and overflow checks
// in every theme at 320 and 1280 px. Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import { AxeBuilder } from "npm:@axe-core/playwright@4.13.0";
import assert from "node:assert/strict";

const binary = Deno.args[0] ?? "target/debug/ikigai-gonk";
const port = 20000 + Math.floor(Math.random() * 20000);
const scratch = await Deno.makeTempDir({ prefix: "gonk-cache-proof-" });
await Deno.mkdir(`${scratch}/config`);
await Deno.writeTextFile(`${scratch}/config/config.toml`, `gonk.port = ${port}
gonk.cache.policy = "fifo"
gonk.cache.max_entries = 123
gonk.cache.max_bytes = 10485760
gonk.cache.partition = { prefix = "urn:fixture:long-prefix-to-check-wrapping-on-narrow-screens:", max_bytes = 4194304, max_entries = 23 }
`);
const homes = ["--config-home", `${scratch}/config`, "--data-home", `${scratch}/data`];
const server = new Deno.Command(binary, {
  args: [...homes, "--no-quic", "--no-backup"],
  stdout: "null",
  stderr: "null",
}).spawn();

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const browser = await chromium.launch();
const failures = [];
// A locator's text, or "" when it is not on the page (as on a refusal).
const textOf = (locator) => locator.innerText({ timeout: 5000 }).catch(() => "");
const check = (ok, said) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${said}`);
  if (!ok) failures.push(said);
};

// A browser context signed in on `invite`, over Chromium's virtual authenticator.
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

async function inviteFor(name, extra) {
  const invited = await new Deno.Command(binary, {
    args: ["passkey", "invite", name, "--ledger", "default=write", ...homes],
  }).output();
  const said = new TextDecoder().decode(invited.stdout);
  assert.ok(invited.success, said + new TextDecoder().decode(invited.stderr));
  const path = `${scratch}/config/gonk/grants.json`;
  const grants = JSON.parse(await Deno.readTextFile(path));
  const holder = grants.grants ?? grants;
  holder[name] = [...holder[name], ...extra];
  await Deno.writeTextFile(path, JSON.stringify(grants, null, 2));
  return said.match(/http:\/\/\S*#invite=\S+/)[0];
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

  const operator = await signedIn(await inviteFor("operator", ["urn:cap:kernel:inspect"]), "operator");
  const page = operator.page;
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const asked = [];
  page.on("request", (r) => {
    const path = new URL(r.url()).pathname;
    if (path.startsWith("/dashboard/")) asked.push({ path, proof: !!r.headers()["gonk-proof"] });
  });

  // ★ The capture's way in: a navigation to the tab's URL.
  const answer = await page.goto(`${base}/dashboard/cache`);
  check(answer.status() === 200, `the navigation answers ${answer.status()}, not a refusal`);
  check(
    !(await textOf(page.locator("main"))).includes("grant doesn't include"),
    "the page does not say the grant lacks the page",
  );
  const panel = page.locator("#dashboard-panel-cache");
  await panel.locator("h3").first().waitFor({ timeout: 10000 }).catch(() => {});
  check(await panel.locator("h3").count() === 3, "the Cache panel shows its three readouts");
  check((await textOf(panel)).includes("Cache entries"), "and names the cache entries part");
  check(
    (await textOf(panel)).includes("needs this browser's sign-in"),
    "the tab says it needs this browser's sign-in",
  );
  check(
    await page.locator("#dashboard-tab-cache").getAttribute("aria-selected", { timeout: 5000 }).catch(() => null) === "true",
    "the Cache tab is selected",
  );
  check(
    asked.some((a) => a.path === "/dashboard/panel/cache" && a.proof),
    "the panel was asked for with a Gonk-Proof",
  );

  // The parts keep polling, each ask signed.
  await page.evaluate(() => {
    for (const elt of document.querySelectorAll("[data-live][hx-get]")) window.htmx.trigger(elt, "gonk:refresh");
  });
  await sleep(2000);
  const parts = asked.filter((a) => a.path.startsWith("/dashboard/part/"));
  check(parts.length >= 3 && parts.every((a) => a.proof), `each part's poll is signed (${parts.length} asks)`);
  check(
    !(await textOf(page.locator("#dashboard-live-state"))).includes("stopped"),
    "the updates did not stop",
  );

  // A switch from another tab loads it too.
  await page.goto(`${base}/dashboard/ledgers`);
  await page.locator("#dashboard-tab-cache").click({ timeout: 5000 }).catch(() => {});
  await page.locator("#dashboard-panel-cache h3").first().waitFor({ timeout: 10000 }).catch(() => {});
  check(await page.locator("#dashboard-panel-cache h3").count() === 3, "a switch to the Cache tab shows its readouts");

  // ★ The same asks with the cookie alone, as a copied session cookie sends them, are refused.
  const bare = await page.evaluate(async () => {
    const out = {};
    for (const path of ["/dashboard/panel/cache", "/dashboard/part/entries", "/dashboard/part/threads", "/dashboard/part/uncached"]) {
      out[path] = (await fetch(path, { headers: { Accept: "text/html" } })).status;
    }
    return out;
  });
  check(Object.values(bare).every((status) => status === 403), `the cookie alone is refused: ${JSON.stringify(bare)}`);

  // With no script, the navigation says why the tab is not shown, and shows no readout.
  const plain = await browser.newContext({ javaScriptEnabled: false, storageState: await operator.context.storageState() });
  const still = await plain.newPage();
  await still.goto(`${base}/dashboard/cache`);
  const noScript = await textOf(still.locator("#dashboard-panel-cache"));
  check(noScript.includes("needs this browser's sign-in") && !noScript.includes("Cache entries"), "with no script the page says why, and names no entry");
  await plain.close();

  // The configured policy and bounds are text at both widths in every theme.
  console.log(`Browser ${browser.version()}, Playwright 1.64.0, @axe-core/playwright 4.13.0`);
  for (const width of [320, 1280]) {
    await page.setViewportSize({ width, height: 900 });
    for (const theme of ["auto", "light", "dark", "high-contrast"]) {
      await page.goto(`${base}/dashboard/cache?theme=${theme}`);
      await panel.getByText("Policy", { exact: true }).waitFor({ timeout: 10000 }).catch(() => {});
      check(await page.locator("html").getAttribute("data-theme") === theme, `rendered theme ${theme}`);
      const totals = await textOf(panel.locator(".readout-totals").first());
      check(
        totals.includes("partitioned (urn:fixture:") && totals.includes("fifo") &&
          totals.includes("of at most 123") && totals.includes("of at most 10.0 MB"),
        `policy and total bounds in text, ${theme} at ${width}px`,
      );
      check(
        await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
        `no page overflow, ${theme} at ${width}px`,
      );
      const { violations } = await new AxeBuilder({ page })
        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
        .analyze();
      check(
        violations.length === 0,
        `axe /dashboard/cache ${theme} at ${width}px: ${violations.map((v) => `${v.id} (${v.nodes[0].target})`).join(", ") || "clean"}`,
      );
    }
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
