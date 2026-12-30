// cargo run --example axe_site -- target/axe-site
// deno run -A tests/browser/inquiries_row_5401.mjs
// Ledger #5401: the Layers page with the one Inquiries row (`inquiry-layers.html`, over the
// scratch inquiry host with invented messages) under the system's light and dark, in every
// theme: the three links are reached by Tab and named in words, the count is said in words, and
// axe-core finds nothing. Ledger #5499: the fixture has new messages in both places, so each
// link's name carries its count ("Waiting inquiries, 2 new", "Spam, 1 new"). Local static fixtures from the real HTTP door; no network publication.
import { chromium } from "npm:playwright@1.64.0";
import { AxeBuilder } from "npm:@axe-core/playwright@4.13.0";
import assert from "node:assert/strict";

const root = Deno.args[0] ?? "target/axe-site";
const types = JSON.parse(await Deno.readTextFile(`${root}/_types.json`));
const server = Deno.serve({ port: 0, hostname: "127.0.0.1", onListen() {} }, async (request) => {
  const path = new URL(request.url).pathname;
  if (!(path in types)) return new Response("Not found", { status: 404 });
  return new Response(await Deno.readFile(`${root}${path}`), {
    headers: { "Content-Type": types[path] },
  });
});
// Ledger #5499: each link's new count is inside the link, so it is part of the link's name.
const LINKS = {
  "/inquiry/view/name/pending": "Waiting inquiries, 2 new",
  "/inquiry/view/name/spam": "Spam, 1 new",
  "/inquiry/view/name/confirmed": "Confirmed spam",
};
const browser = await chromium.launch();
let loads = 0;
try {
  console.log(`Chromium ${browser.version()}`);
  for (const colorScheme of ["light", "dark"]) {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, colorScheme });
    const page = await context.newPage();
    for (const theme of ["auto", "light", "dark", "high-contrast"]) {
      await page.goto(`http://127.0.0.1:${server.addr.port}/inquiry-layers.html`);
      await page.evaluate((theme) => document.documentElement.dataset.theme = theme, theme);
      const row = page.locator(".inquiries-row");
      assert.equal(await row.count(), 1, "one Inquiries row");
      const text = await row.innerText();
      assert.match(text, /\d+ new|nothing new/, `the count in words: ${text}`);
      assert.match(text, /Waiting: /, text);
      // Every link of the row, reached by Tab, its accessible name its words.
      const reached = new Set();
      for (let i = 0; i < 80 && reached.size < 3; i++) {
        await page.keyboard.press("Tab");
        const focused = await page.evaluate(() => {
          const a = document.activeElement;
          return a && a.closest(".inquiries-row") ? [a.getAttribute("href"), a.textContent] : null;
        });
        if (focused && LINKS[focused[0]] === focused[1]) reached.add(focused[0]);
      }
      assert.equal(reached.size, 3, `reached by keyboard: ${[...reached]}`);
      for (const [href, name] of Object.entries(LINKS)) {
        assert.equal(await row.getByRole("link", { name, exact: true }).getAttribute("href"), href);
      }
      const result = await new AxeBuilder({ page })
        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
        .analyze();
      assert.deepEqual(result.violations, [], JSON.stringify(result.violations));
      loads++;
      console.log(`ok inquiry-layers system=${colorScheme} theme=${theme}`);
    }
    await context.close();
  }
  console.log(`all passed: ${loads} loads`);
} finally {
  await browser.close();
  await server.shutdown();
}
