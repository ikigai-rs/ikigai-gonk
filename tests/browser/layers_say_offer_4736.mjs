// Run after `cargo build --example layers-preview`, from the repository root:
// deno run -A tests/browser/layers_say_offer_4736.mjs [target/debug/examples/layers-preview]
//
// Ledger #4736, over the layers preview in its `--passkeys` mode (the anonymous caller holds
// neither of the page's tokens) and two virtual passkeys: one whose grant reads and posts, one
// whose grant only reads. Since ledger #4543 a navigation carries no proof of possession, so the
// door holds `urn:cap:gonk:layers:say` back and leaves its unproven marker. A passkey that may post
// NAVIGATES to a channel layer and is offered the post form; the form's post is signed by
// `web/gonk.js` and lands. The same post with the cookie alone (a copied session cookie) is
// refused. A passkey that only reads is offered no form and is told why. axe on both pages in the
// light and dark themes. Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import { AxeBuilder } from "npm:@axe-core/playwright@4.13.0";
import { TextLineStream } from "jsr:@std/streams@1/text-line-stream";

const binary = Deno.args[0] ?? "target/debug/examples/layers-preview";
const preview = new Deno.Command(binary, {
  args: ["--passkeys"],
  stdout: "piped",
  stderr: "null",
}).spawn();

// The preview's first line is the page; then one invite per passkey, `name url`.
const lines = preview.stdout.pipeThrough(new TextDecoderStream()).pipeThrough(new TextLineStream());
const invites = {};
let base = "";
for await (const line of lines) {
  const [first, second] = line.split(" ");
  if (!second) base = new URL(first).origin;
  else invites[first] = second;
  if (invites.poster && invites.reader) break;
}

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const browser = await chromium.launch();
const failures = [];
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

async function axe(page, path, ready) {
  for (const theme of ["light", "dark"]) {
    await page.goto(`${base}${path}?theme=${theme}`);
    await ready(page);
    const { violations } = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    check(
      violations.length === 0,
      `axe ${path} ${theme}: ${violations.map((v) => `${v.id} (${v.nodes[0].target})`).join(", ") || "clean"}`,
    );
  }
}

try {
  for (let tries = 0;; tries++) {
    try {
      await (await fetch(`${base}/`)).body?.cancel();
      break;
    } catch (error) {
      if (tries >= 100) throw error;
      await sleep(100);
    }
  }

  // ★ A passkey that may post NAVIGATES to the channel: the form is offered.
  const poster = await signedIn(invites.poster, "poster");
  const page = poster.page;
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const posts = [];
  page.on("request", (r) => {
    if (r.method() === "POST" && new URL(r.url()).pathname === "/layers/talk/say") {
      posts.push(!!r.headers()["gonk-proof"]);
    }
  });
  const answer = await page.goto(`${base}/layers/talk`);
  check(answer.status() === 200, `the navigation answers ${answer.status()}`);
  check(await page.locator("form#say").count() === 1, "the navigated page offers the post form");
  check(
    !(await textOf(page.locator("main"))).includes("include posting"),
    "and does not say the grant lacks posting",
  );

  // The form's post, as a person sends it: signed by the page's script, and it lands.
  await page.fill("#say-body", "Posted from a navigated page.");
  await page.locator("form#say button[type=submit]").click();
  await page.locator("#status .flash.ok").waitFor({ timeout: 10000 }).catch(() => {});
  check(
    (await textOf(page.locator("#status"))).includes("Posted to Talk"),
    `the post lands: ${await textOf(page.locator("#status"))}`,
  );
  check(posts.length === 1 && posts[0], `the post carried a Gonk-Proof (${JSON.stringify(posts)})`);
  await page.goto(`${base}/layers/talk`);
  check(
    (await textOf(page.locator("#layer-entries"))).includes("Posted from a navigated page."),
    "the entry is on the page",
  );

  // ★ The cookie alone, as a copied session cookie sends it, posts nothing.
  const bare = await page.evaluate(async () =>
    (await fetch("/layers/talk/say", {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded", "HX-Request": "true" },
      body: "kind=message&body=copied+cookie",
    })).status
  );
  check(bare === 403, `the cookie alone is refused: ${bare}`);
  await page.goto(`${base}/layers/talk`);
  check(
    !(await textOf(page.locator("#layer-entries"))).includes("copied cookie"),
    "and nothing was posted",
  );

  await axe(page, "/layers/talk", (p) => p.locator("form#say").waitFor());

  // A passkey that only reads is offered no form and is told why.
  const reader = await signedIn(invites.reader, "reader");
  reader.page.on("pageerror", (error) => errors.push(error.message));
  await reader.page.goto(`${base}/layers/talk`);
  check(await reader.page.locator("form#say").count() === 0, "a reader is offered no form");
  check(
    (await textOf(reader.page.locator("main"))).includes("Your passkey's grant doesn't include posting here"),
    "and is told why",
  );
  await axe(reader.page, "/layers/talk", (p) => p.locator("#layer-entries").waitFor());

  check(errors.length === 0, `no page errors: ${errors.join("; ")}`);
} finally {
  await browser.close();
  try { preview.kill(); } catch (_) { /* it already stopped */ }
  await preview.status;
}
console.log(failures.length ? `${failures.length} FAILED` : "all passed");
Deno.exit(failures.length ? 1 : 0);
