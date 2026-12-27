// cargo run --example axe_site -- target/axe-site
// deno run -A tests/browser/decision_axe_5269.mjs
// Ledger #5269: the decision page's fixtures (`decision.html`, the anonymous page;
// `decision-rows.html`, rows and the Queue's row; `decision-gap.html`, a ledger not read and the
// Queue still counting) at 1280 and 320 CSS px, under the system's light and dark, in every
// theme: no sideways scroll, the words the state is said in, and no axe-core violation.
// Local static fixtures from the real HTTP door; no network publication.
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
const SAYS = {
  "decision-rows": ["Decide 12 findings in the review Queue", "ranked as priority 1", "Waiting for review", "Needs a person"],
  "decision-gap": ["still counting its findings", "Ledger crew was not read", "2 parts were not read in full"],
  "decision": ["Waiting for your decision"],
};
const browser = await chromium.launch();
let loads = 0;
try {
  console.log(`Chromium ${browser.version()}`);
  for (const width of [1280, 320]) {
    for (const colorScheme of ["light", "dark"]) {
      const context = await browser.newContext({ viewport: { width, height: 900 }, colorScheme });
      const page = await context.newPage();
      const errors = [];
      page.on("pageerror", (error) => errors.push(String(error)));
      page.on("console", (message) => {
        if (message.type() === "error") errors.push(message.text());
      });
      for (const theme of ["auto", "light", "dark", "high-contrast"]) {
        for (const file of Object.keys(SAYS)) {
          await page.goto(`http://127.0.0.1:${server.addr.port}/${file}.html`);
          await page.evaluate((theme) => document.documentElement.dataset.theme = theme, theme);
          const text = await page.locator("#decision").innerText();
          for (const words of SAYS[file]) assert.ok(text.includes(words), `${file}: ${words}\n${text}`);
          const wide = await page.evaluate(() => [document.documentElement.scrollWidth, innerWidth]);
          assert.ok(wide[0] <= wide[1], `${file} ${width}: ${wide}`);
          const result = await new AxeBuilder({ page })
            .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
            .analyze();
          assert.deepEqual(result.violations, [], JSON.stringify(result.violations));
          assert.deepEqual(errors, []);
          loads++;
          console.log(`ok ${file} width=${width} system=${colorScheme} theme=${theme} scrollWidth=${wide[0]}`);
        }
      }
      await context.close();
    }
  }
  console.log(`all passed: ${loads} loads`);
} finally {
  await browser.close();
  await server.shutdown();
}
