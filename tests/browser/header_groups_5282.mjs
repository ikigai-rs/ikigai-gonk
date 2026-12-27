// cargo run --locked --example axe_site -- target/axe-site
// deno run -A tests/browser/header_groups_5282.mjs
// Set GONK_HEADER_SCREENSHOTS=1 to refresh the three checked-in after images.
// The real owner header in the static axe fixture, at phone, tablet and desktop widths.
import { chromium } from "npm:playwright@1.64.0";
import { AxeBuilder } from "npm:@axe-core/playwright@4.13.0";
import assert from "node:assert/strict";

const root = Deno.args[0] ?? "target/axe-site";
const types = JSON.parse(await Deno.readTextFile(`${root}/_types.json`));
const server = Deno.serve({ port: 0, hostname: "127.0.0.1", onListen() {} }, async (request) => {
  const path = new URL(request.url).pathname;
  if (!(path in types)) return new Response("Not found", { status: 404 });
  return new Response(await Deno.readFile(`${root}${path}`), { headers: { "Content-Type": types[path] } });
});
const browser = await chromium.launch();
let checks = 0;
try {
  console.log(`Chromium ${browser.version()}`);
  for (const width of [320, 768, 1280]) for (const size of [100, 200]) {
    for (const theme of ["auto", "light", "dark", "high-contrast"]) for (const scripts of [true, false]) {
      const context = await browser.newContext({ viewport: { width, height: 900 }, javaScriptEnabled: scripts });
      const page = await context.newPage();
      let releaseCount, seeRequest;
      const countGate = new Promise(resolve => releaseCount = resolve);
      const countRequested = new Promise(resolve => seeRequest = resolve);
      if (scripts) await page.route("**/auth/session", route => route.fulfill({ contentType: "application/json", body: JSON.stringify({ label: "laptop", grant: "owner" }) }));
      if (scripts) await page.route("**/queue/depth", async route => {
        seeRequest();
        await countGate;
        await route.fulfill({ contentType: "text/html", body: '<span class="badge-depth count">12</span>' });
      });
      await page.goto(`http://localhost:${server.addr.port}/header-owner.html`, { waitUntil: "load" });
      if (scripts) {
        await Promise.race([countRequested, new Promise((_, reject) => setTimeout(() => reject(new Error("Queue did not poll")), 5000))]);
        await page.locator('#auth-who').waitFor();
        assert.equal(await page.locator('#auth-who').textContent(), 'Signed in as laptop (grant owner)');
      }
      await page.evaluate(({ theme, size }) => {
        document.documentElement.dataset.theme = theme;
        document.documentElement.style.fontSize = `${size}%`;
      }, { theme, size });
      const groups = await page.locator(".nav-group").evaluateAll(nodes => nodes.map(n => n.dataset.group));
      assert.deepEqual(groups, ["work", "outside", "tool"]);
      const dimensions = await page.evaluate(() => [document.documentElement.scrollWidth, innerWidth]);
      assert.ok(dimensions[0] <= dimensions[1], `overflow ${width} ${size} ${theme} ${scripts}: ${dimensions}`);
      for (const target of await page.locator("header a:visible, header button:visible, header select:visible, header summary:visible").all()) {
        const box = await target.boundingBox();
        assert.ok(box.width >= 24 && box.height >= 24, `small target ${await target.evaluate(e => e.outerHTML)}: ${JSON.stringify(box)}`);
      }
      const expected = await page.locator("header a:visible, header button:visible, header select:visible, header summary:visible").evaluateAll(nodes => nodes.map(n => n.outerHTML));
      await page.locator("body").click({ position: { x: 1, y: 1 } });
      const actual = [];
      for (let i = 0; i <= expected.length && actual.length < expected.length; i++) {
        await page.keyboard.press("Tab");
        const active = await page.evaluate(() => document.activeElement.outerHTML);
        if (active.includes('class="skip"')) continue;
        actual.push(active);
      }
      assert.deepEqual(actual, expected, `tab order ${width} ${size} ${theme} ${scripts}`);
      // A badge's first successful answer occupies the already reserved slot.
      const next = page.locator('.nav-group[data-group="outside"] a').first();
      const before = await next.boundingBox();
      if (scripts) {
        releaseCount();
        await page.locator('.queue-badge .badge-depth').waitFor();
      } else {
        await page.locator('.queue-badge').evaluate(node => node.innerHTML = '<span class="badge-depth count">12</span>');
      }
      const after = await next.boundingBox();
      assert.equal(after.x, before.x, `first count moved next link at ${width}`);
      assert.equal(after.y, before.y, `first count moved next link at ${width}`);
      assert.equal(await page.locator('a[href="/dashboard"]').getAttribute("aria-current"), "page");
      if (width >= 768) {
        if (scripts) {
          await page.locator(".layers-count").waitFor();
        } else {
          await page.locator(".layers-badge").evaluate(node => node.innerHTML = '<span class="layers-count">3</span>');
        }
        // Compare offsets from each word because the groups can wrap onto different lines.
        const centers = await page.locator(".bar-pages").evaluate(root => {
          const queue = root.querySelector(".badge-depth");
          const layers = root.querySelector(".layers-count");
          function offset(badge) {
            const word = document.createRange();
            word.selectNodeContents(badge.closest("a").firstChild);
            const center = rect => rect.top + rect.height / 2;
            return center(badge.getBoundingClientRect()) - center(word.getBoundingClientRect());
          }
          const original = queue.outerHTML;
          const results = [];
          for (const kind of ["count", "working", "stuck", "empty"]) {
            queue.className = `badge-depth ${kind}`;
            queue.innerHTML = (kind === "stuck" ? '<span class="state">stuck</span>' : "") +
              `<span class="serious">${kind === "empty" ? 0 : 12}</span>`;
            results.push({ kind, queue: offset(queue), layers: offset(layers) });
          }
          queue.outerHTML = original;
          return results;
        });
        for (const { kind, queue, layers } of centers) {
          const detail = `${width}px ${size}% ${theme} scripts=${scripts} ${kind}: Queue ${queue}px, Layers ${layers}px`;
          assert.ok(Math.abs(queue) <= 1.5 && Math.abs(layers) <= 1.5, `count off center: ${detail}`);
          assert.ok(Math.abs(queue - layers) <= 1.5, `uneven counts: ${detail}`);
        }
        const baselines = await page.locator('.bar-pages').evaluate(root => {
          const nodes = [...root.querySelectorAll('.nav-group-label, .navlink')];
          return nodes.map(node => {
            const marker = document.createElement('span');
            marker.style.cssText = 'display:inline-block;width:0;height:0;vertical-align:baseline';
            const first = [...node.childNodes].find(n => n.nodeType === Node.TEXT_NODE && n.textContent.trim());
            node.insertBefore(marker, first?.nextSibling ?? null);
            const rect = marker.getBoundingClientRect();
            const parent = node.getBoundingClientRect();
            return { baseline: rect.y, top: parent.top, text: node.textContent.trim() };
          });
        });
        for (let i = 1; i < baselines.length; i++) {
          const a = baselines[i - 1], b = baselines[i];
          if (Math.abs(a.top - b.top) < 8) assert.ok(Math.abs(a.baseline - b.baseline) < 1.5, `baseline: ${JSON.stringify([a, b])}`);
        }
      }
      if (scripts) {
        const result = await new AxeBuilder({ page }).include("header.top")
          .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze();
        assert.deepEqual(result.violations, [], JSON.stringify(result.violations));
      }
      if (Deno.env.get("GONK_HEADER_SCREENSHOTS") === "1" && size === 100 && theme === "light" && scripts) {
        await page.evaluate(() => document.activeElement.blur());
        await page.locator('header.top').screenshot({ path: `docs/design/header-bar/built-owner-light-${width}.png` });
      }
      checks++;
      await context.close();
    }
  }
  // These fixtures are the actual server-rendered pages under their configured grants.
  const context = await browser.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  for (const [file, href] of [
    ["dashboard.html", "/dashboard"], ["browse.html", "/browse"],
    ["harness.html", "/harness"], ["sparql.html", "/sparql"],
    ["views.html", "/views"], ["layers-tabs.html", "/layers"],
    ["header-owner-queue.html", "/queue"], ["decision.html", "/decision"],
    ["inquiry-pending.html", "/inquiry/view/name/pending"],
  ]) {
    await page.goto(`http://127.0.0.1:${server.addr.port}/${file}`);
    assert.equal(await page.locator(`.bar-pages a[href="${href}"]`).getAttribute("aria-current"), "page", file);
  }
  await context.close();
  const longContext = await browser.newContext({ viewport: { width: 320, height: 900 } });
  const longPage = await longContext.newPage();
  const label = "l".repeat(60);
  await longPage.route("**/auth/session", route => route.fulfill({ contentType: "application/json", body: JSON.stringify({ label, grant: "owner" }) }));
  await longPage.goto(`http://localhost:${server.addr.port}/header-owner.html`);
  await longPage.locator("#auth-who").waitFor();
  await longPage.evaluate(() => document.documentElement.style.fontSize = "200%");
  assert.equal(await longPage.locator("#auth-who").textContent(), `Signed in as ${label} (grant owner)`);
  const longDimensions = await longPage.evaluate(() => [document.documentElement.scrollWidth, innerWidth]);
  assert.ok(longDimensions[0] <= longDimensions[1], `long sign-in label overflows: ${longDimensions}`);
  await longContext.close();
  console.log(`passed ${checks} header configurations, 9 current-page fixtures, and long-label reflow`);
} finally {
  await browser.close();
  await server.shutdown();
}
