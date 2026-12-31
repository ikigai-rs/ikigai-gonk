// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/stale_kept_5488.mjs [target/debug/ikigai-gonk]
//
// Ledger #5488: text typed over one version of an item is never sent with the digest of a newer
// one, whatever redraws the card in between; and a refused form's text survives another form.
//
// 1. Text is typed in the edit box; another tab saves a newer text; a COMMENT is sent from this
//    tab, which swaps the card for the item as it is now and carries the typed text over. Save is
//    refused, the newer text stands and the typed text is kept.
// 2. The refused text is still in its box after another comment, with its button's words.
// 3. The same as 1 with a refused Close instead of a comment.
// 4. With nothing in between, text typed before a comment saves without a refusal.
// 5. Two clicks on Save say no refusal.
// 6. Text typed before leaving the page, and put back by the browser on Back over a newer item, is
//    refused too.
// 7. At 320 CSS px, a listing row's Close refused by a claim in between: the sentence is an alert,
//    names the item, has the focus and is in view, and the row's button says what going ahead
//    will do.
// 8. At 320 CSS px, a holder that is a long IRI makes nothing scroll sideways on the refusal.
//
// Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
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

  const id = await itemId(2);
  const theirs = (text) => act({ _ledger: "default", _action: "item", _id: id, content: `Edit me\n\n${text}` });
  const openEdit = async () => {
    await page.goto(`${base}/l/default/item/2`);
    await page.locator("#item-edit summary").click();
  };
  const say = async (text) => {
    await page.fill("#comment-content", text);
    await page.locator("#item form:has(#comment-content) button").click();
    check(await until(async () => (await page.locator("#item .comment").allInnerTexts()).some((t) => t.includes(text))), `the comment is drawn (${text})`);
    await sleep(400);
  };
  const save = async () => {
    await page.locator("#item form:has(#edit-content) button[type=submit]").click();
    await sleep(1500);
  };
  const stored = async () => {
    await writer.goto(`${base}/l/default/item/2`);
    return await writer.locator("#edit-content").inputValue();
  };
  const refused = () => page.locator("#write-refused").count();

  // 1.
  await openEdit();
  await page.fill("#edit-content", "Edit me\n\nMine, typed over the first body.");
  await theirs("THEIRS ONE.");
  await say("A remark in between.");
  check((await page.locator("#edit-content").inputValue()).includes("Mine, typed"), "1: the typed text is carried over the comment");
  await save();
  check((await refused()) === 1, "1: Save over a text the box never held is refused");
  check((await stored()).includes("THEIRS ONE."), `1: the newer text stands (${JSON.stringify(await stored())})`);
  check((await page.locator("#edit-content").inputValue()).includes("Mine, typed"), "1: the typed text is kept");

  // 2.
  await theirs("THEIRS TWO.");
  await openEdit();
  await page.fill("#edit-content", "Edit me\n\nMine, refused.");
  await theirs("THEIRS THREE.");
  await save();
  check((await refused()) === 1, "2: refused");
  await say("Why did you change it?");
  check((await page.locator("#edit-content").inputValue()).includes("Mine, refused."), `2: the refused text survives a comment (${JSON.stringify(await page.locator("#edit-content").inputValue())})`);

  // 3.
  await openEdit();
  await page.fill("#edit-content", "Edit me\n\nMine, before a close.");
  await theirs("THEIRS FOUR.");
  await page.locator("#item form:has(#close-reason) button").click();
  check(await until(async () => (await refused()) === 1), "3: the close is refused");
  await sleep(400);
  check((await page.locator("#edit-content").inputValue()).includes("Mine, before a close."), "3: the typed text is carried over the refusal");
  await save();
  check((await stored()).includes("THEIRS FOUR."), `3: the newer text stands (${JSON.stringify(await stored())})`);

  // 4.
  await openEdit();
  await page.fill("#edit-content", "Edit me\n\nMine, with nothing in between.");
  await say("Nothing in between.");
  await save();
  check((await refused()) === 0, "4: no refusal");
  check((await stored()).includes("with nothing in between"), "4: saved");

  // 5.
  await openEdit();
  await page.fill("#edit-content", "Edit me\n\nMine, clicked twice.");
  await page.locator("#item form:has(#edit-content) button[type=submit]").dblclick();
  await sleep(2000);
  check((await refused()) === 0, `5: two clicks say no refusal (${(await refused()) ? await page.locator("#write-refused").innerText() : ""})`);
  check((await stored()).includes("clicked twice"), "5: saved");

  // 6.
  await openEdit();
  await page.locator("#edit-content").fill("Edit me\n\nMine, before I left.");
  await page.goto(`${base}/l/default`);
  await theirs("THEIRS SIX.");
  await page.goBack();
  await sleep(1000);
  if ((await page.locator("#edit-content").inputValue()).includes("before I left")) {
    if (!(await page.evaluate(() => document.getElementById("item-edit").open))) await page.locator("#item-edit summary").click();
    await save();
    check((await refused()) === 1, "6: text the browser put back is refused");
  } else {
    console.log("     6: this browser put nothing back");
  }
  check((await stored()).includes("THEIRS SIX."), `6: the newer text stands (${JSON.stringify(await stored())})`);

  // 7.
  await page.setViewportSize({ width: 320, height: 640 });
  await page.goto(`${base}/l/default`);
  await sleep(1500);
  const row = page.locator('#ledger button[aria-label^="Close #1 "]');
  await row.focus();
  await act({ _ledger: "default", _action: "claim", item: "1", content: "lawnboy-claude" });
  await row.press("Enter");
  check(await until(async () => (await refused()) === 1), "7: the row's close is refused");
  await sleep(1000);
  const listing = await page.evaluate(() => {
    const said = document.getElementById("write-refused");
    const box = said.getBoundingClientRect();
    return {
      words: said.innerText.trim(),
      role: said.getAttribute("role"),
      focused: document.activeElement === said,
      inView: box.top >= 0 && box.bottom <= innerHeight,
      alerts: document.querySelectorAll("[role=alert]").length,
      button: document.querySelector('[aria-describedby="write-refused"]')?.innerText.trim(),
    };
  });
  check(/^Not done: lawnboy-claude claimed #1 .*\. Nothing was closed\.$/.test(listing.words), `7: it names the item (${listing.words})`);
  check(listing.role === "alert" && listing.alerts === 1, "7: one alert");
  check(listing.focused && listing.inView, `7: it has the focus and is in view (${JSON.stringify(listing)})`);
  check(/^Close anyway and end lawnboy-claude's claim/.test(listing.button ?? ""), `7: the row's button says what it will do (${listing.button})`);

  // 8.
  const holder = `urn:iki:host:gonk:client:${"49ad9137".repeat(8)}`;
  await page.goto(`${base}/l/default/item/1`);
  await page.locator("#close-reason").focus();
  await act({ _ledger: "default", _action: "claim", _verb: "Delete", item: "1" });
  await act({ _ledger: "default", _action: "claim", item: "1", content: holder });
  await page.locator("#item form:has(#close-reason) button").click();
  check(await until(async () => (await refused()) === 1), "8: refused");
  const wide = await page.evaluate(() => [document.documentElement.scrollWidth, innerWidth]);
  check(wide[0] <= wide[1], `8: no sideways scroll (${wide[0]} of ${wide[1]})`);
} finally {
  await browser.close();
  server.kill();
  await server.status;
}
if (failures.length) {
  console.error(`${failures.length} failed`);
  Deno.exit(1);
}
