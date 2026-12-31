// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/stale_write_5488.mjs [target/debug/ikigai-gonk]
//
// Ledger #5488 (a page's save or close is refused when the item changed since the page was
// opened), over a scratch gonk and a virtual passkey that may close and edit items in `default`.
//
// 1. Keyboard only, close: on item 1's page, Tab reaches "Close as", the reason is chosen with
//    the arrow keys, and while focus is in the form (which holds the live update) another tab
//    claims the item for lawnboy-claude. Tab reaches Close and Enter sends it. The page says
//    "lawnboy-claude claimed this … Nothing was closed." as an alert, focus is on that sentence,
//    the item is still open, the reason chosen is kept, and the button reads "Close anyway and
//    end lawnboy-claude's claim". Tab reaches that button and Enter closes the item.
// 2. Keyboard only, edit: on item 2's page, the edit section is opened with Enter, text is typed
//    in the body box, and another tab saves a newer text. Tab reaches Save and Enter sends it.
//    The page says "… changed this … Nothing was saved.", focus is on that sentence, the box
//    still holds the typed text, the card shows the newer text, and the button reads "Save over
//    the newer text".
// 3. axe-core (wcag2a, 2aa, 21a, 21aa, 22aa) reports no violation, and nothing scrolls sideways,
//    at 320 and 1280 CSS px on a page holding a refused close and on one holding a refused edit.
//
// Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import { AxeBuilder } from "npm:@axe-core/playwright@4.13.0";
import assert from "node:assert/strict";
import { signedAct } from "./signed_act.mjs";

const binary = Deno.args[0] ?? "target/debug/ikigai-gonk";
const port = 20000 + Math.floor(Math.random() * 20000);
const scratch = await Deno.makeTempDir({ prefix: "gonk-stale-" });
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
const check = (ok, said) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${said}`);
  if (!ok) failures.push(said);
};
const until = async (test, ms = 10_000) => {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (await test()) return true;
    await sleep(200);
  }
  return await test();
};
// Tab until `test` holds for the focused element, at most 200 presses.
const tabTo = async (page, test) => {
  for (let i = 0; i < 200; i++) {
    if (await page.evaluate(test)) return true;
    await page.keyboard.press("Tab");
  }
  return await page.evaluate(test);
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
  await page.fill("#enrol-label", "keyboard");
  await page.locator("#enrol-form button[type=submit]").click();
  await page.locator("#status .flash.ok").waitFor();
  await page.locator("#auth-login").click();
  await page.locator("#auth-who").waitFor();

  const writer = await context.newPage();
  const act = signedAct(writer, base);
  await act({ _ledger: "default", _action: "append", content: "Close me from an old page" });
  await act({ _ledger: "default", _action: "append", content: "Edit me from an old page\n\nThe first body." });
  const itemId = async (n) => {
    await writer.goto(`${base}/l/default/item/${n}`);
    return await writer.locator('#item input[name="_id"]').first().getAttribute("value");
  };

  // 1. Close, keyboard only.
  await page.goto(`${base}/l/default/item/1`);
  await page.evaluate(() => document.activeElement?.blur());
  check(await tabTo(page, () => document.activeElement?.id === "close-reason"), "Tab reaches Close as");
  await page.keyboard.press("ArrowDown");
  const chosen = await page.locator("#close-reason").inputValue();
  await act({ _ledger: "default", _action: "claim", item: "1", content: "lawnboy-claude" });
  await page.keyboard.press("Tab");
  const onClose = await page.evaluate(() => document.activeElement?.textContent?.trim());
  check(onClose === "Close", `the next Tab is the Close button (${onClose})`);
  await page.keyboard.press("Enter");
  const refusal = page.locator("#write-refused");
  check(await until(async () => (await refusal.count()) > 0), "the refusal is drawn");
  const sentence = (await refusal.innerText()).trim();
  check(/lawnboy-claude claimed this .*\. Nothing was closed\.$/.test(sentence), `it says who claimed it (${sentence})`);
  check((await refusal.getAttribute("role")) === "alert", "the sentence is an alert");
  check(await until(() => page.evaluate(() => document.activeElement?.id === "write-refused"), 3_000), "focus is on the sentence");
  check((await page.locator("#item .badge.open").count()) > 0, "the item is still open");
  check((await page.locator("#close-reason").inputValue()) === chosen, `the reason chosen is kept (${chosen})`);
  const ahead = (await page.locator('#item form[data-refused] button[type="submit"]').innerText()).trim();
  check(ahead === "Close anyway and end lawnboy-claude's claim", `the button names what it will do (${ahead})`);

  // 3, on the refused close.
  for (const width of [320, 1280]) {
    await page.setViewportSize({ width, height: 800 });
    const result = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    check(result.violations.length === 0, `refused close at ${width} px: axe-core finds no violation (${JSON.stringify(result.violations.map((v) => v.id))})`);
    const wide = await page.evaluate(() => [document.documentElement.scrollWidth, window.innerWidth]);
    check(wide[0] <= wide[1], `refused close at ${width} px: no sideways scroll (${wide[0]} of ${wide[1]})`);
  }
  await page.setViewportSize({ width: 1280, height: 900 });

  check(
    await tabTo(page, () => document.activeElement?.closest?.("form[data-refused]") && document.activeElement.type === "submit"),
    "Tab reaches the go-ahead button",
  );
  await page.keyboard.press("Enter");
  check(
    await until(async () => (await page.locator("#item .badge.closed").count()) > 0),
    "going ahead closes the item",
  );
  check((await page.locator("#write-refused").count()) === 0, "and says no refusal");

  // 2. Edit, keyboard only.
  const id2 = await itemId(2);
  await page.goto(`${base}/l/default/item/2`);
  await page.evaluate(() => document.activeElement?.blur());
  check(await tabTo(page, () => document.activeElement?.matches?.("#item-edit summary")), "Tab reaches Edit title, body and priority");
  await page.keyboard.press("Enter");
  check(await page.evaluate(() => document.getElementById("item-edit").open), "Enter opens the edit section");
  check(await tabTo(page, () => document.activeElement?.id === "edit-content"), "Tab reaches the text box");
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" My careful addition.");
  const typed = await page.locator("#edit-content").inputValue();
  await act({ _ledger: "default", _action: "item", _id: id2, content: "Edit me from an old page\n\nTheir newer body." });
  check(await tabTo(page, () => document.activeElement?.textContent?.trim() === "Save"), "Tab reaches Save");
  await page.keyboard.press("Enter");
  check(await until(async () => (await page.locator("#write-refused").count()) > 0), "the refused save is drawn");
  const saidEdit = (await page.locator("#write-refused").innerText()).trim();
  check(/changed this .*\. Nothing was saved\.$/.test(saidEdit), `it says the item changed (${saidEdit})`);
  check(await until(() => page.evaluate(() => document.activeElement?.id === "write-refused"), 3_000), "focus is on the sentence");
  check((await page.locator("#edit-content").inputValue()) === typed, "the typed text is kept");
  check((await page.locator("#item").innerText()).includes("Their newer body."), "the card shows the newer text");
  const save = (await page.locator('#item form[data-refused] button[type="submit"]').innerText()).trim();
  check(save === "Save over the newer text", `the button names what it will do (${save})`);
  for (const width of [320, 1280]) {
    await page.setViewportSize({ width, height: 800 });
    const result = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    check(result.violations.length === 0, `refused edit at ${width} px: axe-core finds no violation (${JSON.stringify(result.violations.map((v) => v.id))})`);
    const wide = await page.evaluate(() => [document.documentElement.scrollWidth, window.innerWidth]);
    check(wide[0] <= wide[1], `refused edit at ${width} px: no sideways scroll (${wide[0]} of ${wide[1]})`);
  }
} finally {
  await browser.close();
  server.kill();
  await server.status;
}
if (failures.length) {
  console.error(`${failures.length} failed`);
  Deno.exit(1);
}
