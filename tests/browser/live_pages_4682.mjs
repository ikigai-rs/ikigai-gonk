// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/live_pages_4682.mjs [target/debug/ikigai-gonk]
//
// Ledger #4682, over a scratch gonk and a virtual passkey, in real time (the token is asked every
// 10 s): a write from another tab appears on an open ledger page and item page with no reload,
// focus and scroll where they were, said once; a redraw is HELD while text is typed into the
// search, said once, and delivered when the field is left; a paused page asks nothing; the page
// passes axe WCAG 2.2 A/AA with the held notice showing. Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import { AxeBuilder } from "npm:@axe-core/playwright@4.13.0";
import assert from "node:assert/strict";

const binary = Deno.args[0] ?? "target/debug/ikigai-gonk";
const port = 20000 + Math.floor(Math.random() * 20000);
const scratch = await Deno.makeTempDir({ prefix: "gonk-live-pages-" });
await Deno.mkdir(`${scratch}/config`);
await Deno.writeTextFile(
  `${scratch}/config/config.toml`,
  `gonk.port = ${port}\n`,
);
const homes = [
  "--config-home",
  `${scratch}/config`,
  "--data-home",
  `${scratch}/data`,
];
const server = new Deno.Command(binary, {
  args: [...homes, "--no-quic", "--no-backup"],
  stdout: "null",
  stderr: "null",
}).spawn();

const POLL_MS = 10_000;
const SLACK_MS = 6_000;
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

  const context = await browser.newContext({
    viewport: { width: 1280, height: 900 },
    reducedMotion: "reduce",
  });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error" && !/status of (304|403)/.test(message.text())) {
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

  // A second tab in the same sign-in, for the writes the Dashboard should see.
  const writer = await context.newPage();
  // ★ Through the page's own forms: since ledger #4543 a write carries the browser's proof, which
  // gonk.js adds to a form's submit and a bare fetch would not.
  const submit = async (button) => {
    const answered = writer.waitForResponse((r) => new URL(r.url()).pathname === "/act");
    await button.click();
    const response = await answered;
    assert.ok(response.status() < 400, `the write answered ${response.status()}`);
  };
  const act = async (fields) => {
    if (fields._action === "append") {
      await writer.goto(`${base}/l/default`);
      await writer.fill("#file-content", fields.content);
      await submit(writer.locator("form.file button[type=submit]"));
    } else {
      await writer.goto(`${base}/l/default/item/${fields.item}`);
      await writer.fill("#comment-content", fields.content);
      await submit(writer.getByRole("button", { name: "Comment", exact: true }));
    }
  };
  for (let n = 1; n <= 12; n++) {
    await act({ _ledger: "default", _action: "append", content: `sample ${n}` });
  }


  const tokens = [];
  page.on("response", (response) => {
    const url = new URL(response.url());
    if (url.pathname.endsWith("/rev")) tokens.push(url.pathname);
  });
  const status = () => page.locator("#status").textContent();
  const listed = (title) =>
    page.evaluate((title) => document.querySelector("#ledger").textContent.includes(title), title);

  // 1. An idle page: a write elsewhere appears, nothing else moves.
  await page.goto(`${base}/l/default`);
  await page.locator("#live-pause").waitFor();
  check(
    /updates itself/.test(await page.locator("#live-state").textContent()),
    "the sentence says the page updates itself once the script runs",
  );
  await page.evaluate(() => {
    window.pageMark = 1;
    window.scrollTo(0, 120);
    document.activeElement.blur();
  });
  const scrolled = await page.evaluate(() => window.scrollY);
  let from = tokens.length;
  await sleep(POLL_MS + 3_000);
  check(tokens.length - from >= 1, `the page asks for its token (${tokens.length - from} asks)`);
  check(!/updated/.test(await status()), "an unchanged token says nothing");
  await act({ _ledger: "default", _action: "append", content: "from another tab" });
  await page.waitForFunction(
    () => document.querySelector("#ledger").textContent.includes("from another tab"),
    null,
    { timeout: POLL_MS + 6_000 },
  );
  check(true, "a new item from another tab appears within one poll, with no reload");
  check(await page.evaluate(() => window.pageMark === 1), "the page was not reloaded");
  check(await page.evaluate(() => window.scrollY) === scrolled, "the scroll position is kept");
  check(
    await page.evaluate(() => document.activeElement === document.body),
    "focus is not moved",
  );
  check(/This list updated\./.test(await status()), "the update is said in #status");
  check(((await status()).match(/This list updated/g) || []).length === 1, "once");

  // 2. Mid-decision: text typed into the search holds the redraw, and says so once.
  await page.fill("#search-text", "half-typed");
  await page.locator("#search-text").focus();
  await act({ _ledger: "default", _action: "append", content: "while typing" });
  await sleep(POLL_MS + 4_000);
  check(!(await listed("while typing")), "a redraw is held while text is typed");
  check(await page.locator("#search-text").inputValue() === "half-typed", "the typed text is kept");
  check(await page.locator(".live-stale").isVisible(), "the held notice shows");
  check(/has changed since it was drawn/.test(await status()), "and is said in #status");
  await sleep(POLL_MS + 2_000);
  check(
    ((await status()).match(/has changed since it was drawn/g) || []).length === 1,
    "it is said once, not every poll",
  );
  check(
    await page.evaluate(() => document.activeElement && document.activeElement.id === "search-text"),
    "focus stays in the field",
  );
  const axe = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze();
  check(axe.violations.length === 0, `axe WCAG A/AA with the held notice: ${JSON.stringify(axe.violations.map((v) => v.id))}`);
  // Leaving it: the field emptied and focus gone, the redraw is delivered.
  await page.fill("#search-text", "");
  await page.evaluate(() => document.activeElement.blur());
  await page.waitForFunction(
    () => document.querySelector("#ledger").textContent.includes("while typing"),
    null,
    { timeout: POLL_MS + 6_000 },
  );
  check(true, "the held redraw arrives once the field is left");

  // 3. Paused: nothing is asked, and nothing changes.
  await page.locator("#live-pause").click();
  check(await page.locator("#live-pause").textContent() === "Resume updates", "the control pauses");
  from = tokens.length;
  await act({ _ledger: "default", _action: "append", content: "while paused" });
  await sleep(POLL_MS + 3_000);
  check(tokens.length === from, "a paused page asks nothing");
  check(!(await listed("while paused")), "and shows nothing new");
  from = tokens.length;
  await page.locator("#live-pause").click();
  await page.waitForFunction(
    () => document.querySelector("#ledger").textContent.includes("while paused"),
    null,
    { timeout: 6_000 },
  );
  check(true, "resuming asks at once");
  await sleep(500);
  check(
    await page.evaluate(() => document.activeElement && document.activeElement.id === "live-pause"),
    "and focus is back on the control the redraw brought",
  );

  // 4. An item page: a comment from another tab appears.
  await page.goto(`${base}/l/default/item/1`);
  await page.locator("#live-pause").waitFor();
  await page.evaluate(() => { window.pageMark = 2; document.activeElement.blur(); });
  await act({ _ledger: "default", _action: "comment", item: "1", content: "a comment from elsewhere" });
  await page.waitForFunction(
    () => document.querySelector("#item").textContent.includes("a comment from elsewhere"),
    null,
    { timeout: POLL_MS + 6_000 },
  );
  check(await page.evaluate(() => window.pageMark === 2), "an item page shows a comment made elsewhere, with no reload");

  check(errors.length === 0, `no page or console errors: ${JSON.stringify(errors)}`);
  console.log(`Chromium ${browser.version()}`);
} finally {
  await browser.close();
  server.kill("SIGTERM");
  await server.status;
  await Deno.remove(scratch, { recursive: true }).catch(() => {});
}
if (failures.length) {
  console.log(`${failures.length} failure(s)`);
  Deno.exit(1);
}
console.log("all checks passed");
