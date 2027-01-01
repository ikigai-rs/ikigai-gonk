// deno run -A tests/browser/stuck_4831.mjs [target/debug/ikigai-gonk]
// Use the ikigai CLI on a private scratch socket for the two condition writes.
import { chromium } from "npm:playwright@1.64.0";
import { AxeBuilder } from "npm:@axe-core/playwright@4.13.0";
import assert from "node:assert/strict";

const dir = await Deno.makeTempDir({ prefix: "stuck-" });
const socket = dir + "/sock";
const port = 20000 + Math.floor(Math.random() * 20000);
const base = "http://localhost:" + port;
const server = new Deno.Command(Deno.args[0] ?? "target/debug/ikigai-gonk", {
  args: ["--config-home", dir + "/config", "--data-home", dir + "/data",
    "--socket", socket, "--port", String(port), "--no-backup", "--no-quic"],
  stdout: "null", stderr: "null",
}).spawn();
const browser = await chromium.launch();
async function write(command) {
  const result = await new Deno.Command("ikigai", {
    args: ["--connect", socket, "-c", command],
  }).output();
  assert(result.success, new TextDecoder().decode(result.stderr));
}
try {
  for (let i = 0; ; i++) {
    try {
      await (await fetch(base + "/")).body?.cancel();
      break;
    } catch (error) {
      if (i >= 150) throw error;
      await new Promise((resolve) => setTimeout(resolve, 200));
    }
  }
  await write("sink urn:iki:ledger:append content=Parent");
  await write("sink urn:iki:ledger:append content=Child");
  const context = await browser.newContext();
  const live = await context.newPage();
  await live.goto(base + "/dashboard");
  await live.evaluate(() => window.originalDocument = document);
  const count = live.getByRole("link", { name: "1 item cannot be closed as things stand" });
  assert.equal(await count.count(), 0);
  const condition = "@prefix l: <https://ikigai-rs.dev/ns/ledger#> . [] a l:Condition; l:requires [ <http://www.w3.org/2000/01/rdf-schema#label> 'child work xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx'; l:partyLink l:parent ] .";
  await write('sink urn:iki:ledger:item:1:condition content="' + condition + '"');
  await count.waitFor({ timeout: 45000 });
  console.log("The count appeared on the open Dashboard.");

  const off = await browser.newContext({ javaScriptEnabled: false, viewport: { width: 320, height: 800 } });
  const still = await off.newPage();
  await still.goto(base + "/dashboard");
  await still.locator('a[href$="/doctor#stuck"]').click();
  await still.locator("#stuck + ol li a").click();
  await still.locator('a[href="#close-missing"]').click();
  assert.match(await still.locator("#close-missing + ul").innerText(), /child work/);
  console.log("Read the reason and missing requirement with scripts disabled.");

  const page = await context.newPage();
  for (const theme of ["auto", "light", "dark", "high-contrast"]) {
    for (const width of [320, 1280]) {
      await page.setViewportSize({ width, height: 800 });
      for (const path of ["/dashboard", "/l/default/doctor", "/l/default/item/1"]) {
        await page.goto(base + path + "?theme=" + theme);
        const axe = await new AxeBuilder({ page })
          .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze();
        assert.deepEqual(axe.violations.map((v) => v.id), [], path);
        assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), path);
      }
      console.log(browser.version(), theme, width, "axe and reflow passed");
    }
  }
  for (const path of ["/dashboard", "/l/default/doctor", "/l/default/item/1"]) {
    await page.goto(base + path);
    await page.evaluate(() => document.documentElement.style.zoom = "200%");
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), path);
  }
  console.log("200% CSS zoom passed.");
  await page.goto(base + "/dashboard");
  for (const [selector, destination] of [
    ['a[href$="/doctor#stuck"]', "**/doctor#stuck"],
    ["#stuck + ol li a", "**/item/*"],
    ['a[href="#close-missing"]', "**#close-missing"],
  ]) {
    const link = page.locator(selector);
    for (let i = 0; i < 50 && !(await link.evaluate(el => el === document.activeElement)); i++) {
      await page.keyboard.press("Tab");
    }
    assert(await link.evaluate(el => el === document.activeElement && el.matches(":focus-visible")));
    await page.keyboard.press("Enter");
    await page.waitForURL(destination);
  }
  await live.bringToFront();
  await write("sink urn:iki:ledger:link item=2 content=1 type=parent");
  await count.waitFor({ state: "detached", timeout: 45000 });
  assert(await live.evaluate(() => window.originalDocument === document));
  for (const theme of ["auto", "light", "dark", "high-contrast"]) {
    for (const width of [320, 1280]) {
      await page.setViewportSize({ width, height: 800 });
      await page.goto(base + "/l/default/item/1?theme=" + theme);
      const axe = await new AxeBuilder({ page })
        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze();
      assert.deepEqual(axe.violations.map((v) => v.id), []);
      assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
      assert.equal(await page.locator("#close-missing + ul li a").innerText(), "#2");
    }
  }
  await page.goto(base + "/l/default/item/1");
  const keyboardItem = page.locator("#close-missing + ul li a");
  for (let i = 0; i < 50 && !(await keyboardItem.evaluate(el => el === document.activeElement)); i++) {
    await page.keyboard.press("Tab");
  }
  assert(await keyboardItem.evaluate(el => el === document.activeElement && el.matches(":focus-visible")));
  await page.keyboard.press("Enter");
  assert.match(await page.locator("h1").innerText(), /Child/);
  await still.goto(base + "/l/default/item/1");
  const missingItem = still.locator("#close-missing + ul li a");
  assert.equal(await missingItem.innerText(), "#2");
  await missingItem.click();
  assert.match(still.url(), /\/l\/default\/item\//);
  assert.match(await still.locator("h1").innerText(), /Child/);
  console.log("Keyboard links worked, the count cleared without a reload, and the missing item link worked without script.");
} finally {
  await browser.close();
  server.kill("SIGINT");
  await server.status;
  await Deno.remove(dir, { recursive: true });
}
