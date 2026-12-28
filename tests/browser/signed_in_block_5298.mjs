// cargo run --locked --example axe_site -- target/axe-site
// deno run -A tests/browser/signed_in_block_5298.mjs [target/axe-site]
// Set GONK_SIGNED_IN_SCREENSHOTS=after to refresh the checked-in after images; with
// GONK_SIGNED_IN_BEFORE=<dir holding an older gonk.js and gonk.css> and
// GONK_SIGNED_IN_SCREENSHOTS=before, the same pages over the older script and styles.
//
// Ledger #5298, docs/design/header-bar.md section 5: the short signed-in block over the real
// owner header in the static axe fixture. On screen "laptop · grant owner", read as "Signed in as
// laptop, grant owner"; several grants say "grants"; a long label wraps inside a block at most
// 36 characters wide, never cut short; each sign-in or sign-out button keeps its words at 24 px and 0.9 rem;
// and the other states of the section's table show what it says.
import { chromium } from "npm:playwright@1.64.0";
import assert from "node:assert/strict";

const root = Deno.args[0] ?? "target/axe-site";
const types = JSON.parse(await Deno.readTextFile(`${root}/_types.json`));
const before = Deno.env.get("GONK_SIGNED_IN_BEFORE");
const shots = Deno.env.get("GONK_SIGNED_IN_SCREENSHOTS");
const server = Deno.serve({ port: 0, hostname: "127.0.0.1", onListen() {} }, async (request) => {
  const path = new URL(request.url).pathname;
  if (!(path in types)) return new Response("Not found", { status: 404 });
  const name = path.split("/").pop();
  const file = before && (name === "gonk.js" || name === "gonk.css") ? `${before}/${name}` : `${root}${path}`;
  return new Response(await Deno.readFile(file), { headers: { "Content-Type": types[path] } });
});
const port = server.addr.port;
const browser = await chromium.launch();
let passed = 0;

// What a sighted reader sees in the block: each part's text, skipping the visually hidden ones,
// with the CSS mark before the grant where it is drawn.
const onScreen = (page) => page.locator("#auth-who").evaluate((who) => {
  const parts = [];
  for (const node of who.childNodes) {
    if (node.nodeType !== Node.ELEMENT_NODE) { parts.push(node.textContent); continue; }
    const style = getComputedStyle(node);
    if (style.position === "absolute" && node.getBoundingClientRect().width <= 1) continue;
    const mark = getComputedStyle(node, "::before").content;
    if (mark && mark !== "none" && mark !== "normal") parts.push(` ${JSON.parse(mark.split(" / ")[0])} `);
    parts.push(node.textContent);
  }
  return parts.join("").replace(/\s+/g, " ").trim();
});

async function open({ session, width = 1280, size = 100, host = "localhost", passkeys = true }) {
  const context = await browser.newContext({ viewport: { width, height: 900 } });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  if (!passkeys) await page.addInitScript(() => { delete window.PublicKeyCredential; });
  await page.route("**/auth/session", (route) =>
    route.fulfill({ contentType: "application/json", body: JSON.stringify(session) }));
  await page.route("**/queue/depth", (route) =>
    route.fulfill({ contentType: "text/html", body: '<span class="badge-depth count">12</span>' }));
  await page.goto(`http://${host}:${port}/header-owner.html`, { waitUntil: "load" });
  await page.evaluate((size) => { document.documentElement.style.fontSize = `${size}%`; }, size);
  return { context, page, errors };
}

async function check(name, body) {
  await body();
  passed++;
  console.log(`ok ${name}`);
}

const ONE = { label: "laptop", grant: "owner", grants: ["owner"] };
const THREE = {
  label: "laptop",
  grant: "owner, release-signer, reviewer",
  grants: ["owner", "release-signer", "reviewer"],
};

try {
  console.log(`Chromium ${browser.version()}`);
  if (shots) {
    for (const width of [320, 1280]) {
      const { context, page } = await open({ session: ONE, width });
      await page.locator("#auth-who").waitFor();
      await page.locator("header.top").screenshot({ path: `docs/design/header-bar/signed-in-${shots}-${width}.png` });
      await context.close();
    }
    console.log(`wrote the ${shots} screenshots`);
    Deno.exit(0);
  }

  await check("one grant reads 'laptop · grant owner', and is read in full", async () => {
    const { context, page, errors } = await open({ session: ONE });
    await page.locator("#auth-who").waitFor();
    assert.equal(await page.textContent("#auth-who"), "Signed in as laptop, grant owner");
    assert.equal(await onScreen(page), "laptop · grant owner");
    const look = await page.evaluate(() => {
      const name = getComputedStyle(document.querySelector("#auth-who .who-name"));
      const grant = getComputedStyle(document.querySelector("#auth-who .who-grant"));
      const fg = getComputedStyle(document.body).color;
      const mark = getComputedStyle(document.querySelector("#auth-who .who-grant"), "::before").content;
      return { weight: name.fontWeight, name: name.color, fg, grant: grant.color, mark };
    });
    assert.equal(look.weight, "600");
    assert.equal(look.name, look.fg, "the label is in the text color");
    assert.notEqual(look.grant, look.fg, "the grant is muted");
    assert.equal(look.mark, '"·" / ""', "the mark's alternative text is empty");
    assert.deepEqual(errors, []);
    await context.close();
  });

  await check("three grants say 'grants'", async () => {
    const { context, page } = await open({ session: THREE });
    await page.locator("#auth-who").waitFor();
    assert.equal(await page.textContent("#auth-who"), "Signed in as laptop, grants owner, release-signer, reviewer");
    assert.equal(await onScreen(page), "laptop · grants owner, release-signer, reviewer");
    await context.close();
  });

  // Sixty narrow letters fit on one line at 320 px; sixty wide ones, with no space to break at,
  // and sixty characters of words must wrap.
  for (const label of ["l".repeat(60), "W".repeat(60), "the laptop on the third floor by the window that faces north"]) {
    for (const size of [100, 200]) {
      await check(`a ${label.length}-character label wraps at 320 px and ${size}% text`, async () => {
        const { context, page } = await open({ session: { ...ONE, label }, width: 320, size });
        await page.locator("#auth-who").waitFor();
        assert.equal(await page.textContent("#auth-who .who-name"), label, "never cut short");
        const m = await page.evaluate(() => {
          const who = document.getElementById("auth-who");
          const name = who.querySelector(".who-name");
          const ch = document.createElement("span");
          ch.style.cssText = "position:absolute;visibility:hidden;white-space:pre";
          ch.textContent = "0".repeat(36);
          who.append(ch);
          const limit = ch.getBoundingClientRect().width;
          ch.remove();
          return {
            scroll: [document.documentElement.scrollWidth, innerWidth],
            width: who.getBoundingClientRect().width,
            limit,
            lines: name.getClientRects().length,
            fits: [...name.getClientRects()].every((r) => r.left >= who.getBoundingClientRect().left - 0.5
              && r.right <= who.getBoundingClientRect().right + 0.5),
            single: (() => {
              const probe = document.createElement("span");
              probe.style.cssText = "position:absolute;visibility:hidden;white-space:pre;font-weight:600";
              probe.textContent = name.textContent;
              who.append(probe);
              const w = probe.getBoundingClientRect().width;
              probe.remove();
              return w;
            })(),
            clipped: name.scrollWidth > name.clientWidth + 1 && getComputedStyle(name).overflow !== "visible",
            ellipsis: getComputedStyle(name).textOverflow,
            title: who.title || name.title,
          };
        });
        assert.ok(m.scroll[0] <= m.scroll[1], `sideways scroll: ${m.scroll}`);
        assert.ok(m.width <= m.limit + 1, `wider than 36 characters: ${m.width} > ${m.limit}`);
        assert.ok(m.fits, "every line of the label stays inside the block");
        if (m.single > m.width) assert.ok(m.lines > 1, `the label wraps: ${JSON.stringify(m)}`);
        assert.equal(m.clipped, false);
        assert.notEqual(m.ellipsis, "ellipsis");
        assert.equal(m.title, "", "not only in a tooltip");
        await context.close();
      });
    }
  }

  await check("no proof key: the name, Reopen writes with passkey, then Sign out on all devices", async () => {
    const { context, page } = await open({ session: ONE });
    await page.locator("#auth-reassert").waitFor();
    const shown = await page.locator("#auth > :not([hidden])").evaluateAll((nodes) => nodes.map((n) => n.id));
    assert.deepEqual(shown, ["auth-who", "auth-reassert", "auth-logout"]);
    assert.equal(await page.textContent("#auth-reassert"), "Reopen writes with passkey");
    await context.close();
  });

  for (const [id, label, session] of [
    ["auth-reassert", "Reopen writes with passkey", ONE],
    ["auth-login", "Sign in with passkey", {}],
    ["auth-logout", "Sign out on all devices", ONE],
  ]) {
    for (const size of [100, 200]) {
      await check(`${label} keeps its words and target size (${size}% text)`, async () => {
        const { context, page } = await open({ session, size });
        const button = page.locator(`#${id}`);
        await button.waitFor();
        assert.equal(await button.textContent(), label);
        const b = await button.evaluate((n) => ({
          height: n.getBoundingClientRect().height,
          width: n.getBoundingClientRect().width,
          font: parseFloat(getComputedStyle(n).fontSize),
          rem: parseFloat(getComputedStyle(document.documentElement).fontSize),
        }));
        if (size === 100) assert.equal(b.height, 24, label);
        assert.equal(b.font, 0.9 * b.rem);
        assert.ok(b.height >= 24 && b.width >= 24, JSON.stringify(b));
        await context.close();
      });
    }
  }

  await check("signed out: Sign in with passkey only", async () => {
    const { context, page } = await open({ session: {} });
    await page.locator("#auth-login").waitFor();
    const shown = await page.locator("#auth > :not([hidden])").evaluateAll((nodes) => nodes.map((n) => n.id));
    assert.deepEqual(shown, ["auth-login"]);
    await context.close();
  });

  await check("no passkey support: the sentence in the sign-in button's place", async () => {
    const { context, page } = await open({ session: ONE, passkeys: false });
    await page.locator("#auth-localhost").waitFor();
    const shown = await page.locator("#auth > :not([hidden])").evaluateAll((nodes) => nodes.map((n) => n.id));
    assert.deepEqual(shown, ["auth-localhost"]);
    assert.equal(await page.textContent("#auth-localhost"), "This browser has no passkey support");
    await context.close();
  });

  await check("the wrong host: Passkeys need localhost", async () => {
    const { context, page } = await open({ session: ONE, host: "127.0.0.1" });
    await page.locator("#auth-localhost").waitFor();
    const shown = await page.locator("#auth > :not([hidden])").evaluateAll((nodes) => nodes.map((n) => n.id));
    assert.deepEqual(shown, ["auth-localhost"]);
    assert.equal(await page.textContent("#auth-localhost"), "Passkeys need localhost");
    await context.close();
  });

  console.log(`passed ${passed} signed-in block checks`);
} finally {
  await browser.close();
  await server.shutdown();
}
