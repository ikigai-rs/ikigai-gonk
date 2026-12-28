// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/questions_5265.mjs [target/debug/ikigai-gonk]
//
// Ledger #5265 (questions reach a person), over a scratch gonk and a virtual passkey that may
// close items in `default`. Item 1 is claimed by the passkey's person and asked two questions.
//
// 1. Keyboard: on the item's page, Tab reaches the first answer's text box, the answer is typed,
//    Tab reaches "Answer" and Enter sends it; the question then says "answered by", its form is
//    gone, and the second question's form is still there.
// 2. Two tabs: tab A types in the second question's box and in the comment box; tab B answers
//    the second question. Tab A holds the live update and says "This item changed." in #status,
//    its typed text and focus intact. Tab A then sends its answer: refused (the first answer
//    wins), the refusal names who answered, and the text it typed is still in the box.
// 3. Sending one form keeps another's unsent text: with text in the comment box, an answer sent
//    from the page leaves the comment box's text in place.
// 4. axe-core (wcag2a, 2aa, 21a, 21aa, 22aa) reports no violation, and nothing scrolls sideways,
//    at 320 and 1280 CSS px on the item's page and on /decision.
// 5. Rework 2, the item's live update, on item 4 (the passkey may edit it, so its card holds the
//    edit form, whose body box is drawn full) beside item 5:
//    a. Untouched, focus outside the card: a comment on item 4 shows without a reload, and
//       "This item was updated." is said once.
//    b. Three comments on item 5: the card is not redrawn and nothing is said.
//    c. Text typed in the comment box: three comments on item 5 say nothing; one on item 4 says
//       "This item changed. The new version shows when you send or clear what you typed." once.
//       Clearing the text shows the new version, focus still in the box.
//    d. "Edit title, body and priority", opened, stays open across a live redraw and across the
//       swap after another form (the comment form) is sent.
//
// Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import { AxeBuilder } from "npm:@axe-core/playwright@4.13.0";
import assert from "node:assert/strict";
import { signedAct } from "./signed_act.mjs";

const binary = Deno.args[0] ?? "target/debug/ikigai-gonk";
const port = 20000 + Math.floor(Math.random() * 20000);
const scratch = await Deno.makeTempDir({ prefix: "gonk-questions-" });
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
// One poll (15 s), the redraw's fetch, and slack.
const POLL_WAIT = 40_000;
const until = async (test, ms = POLL_WAIT) => {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (await test()) return true;
    await sleep(400);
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
  const ask = async (item, text) =>
    await act({ _ledger: "default", _action: "comment", item, epoch: "1", asks: "true", content: text });
  const prepare = async (n) => {
    await act({ _ledger: "default", _action: "append", content: `Migrate column ${n}` });
    await act({ _ledger: "default", _action: "claim", item: String(n), content: "worker-1", lease: "PT30M" });
    await ask(String(n), "Keep the old column for one release? <b>bold</b>");
    await ask(String(n), "Drop the index too?");
  };
  for (const n of [1, 2, 3]) await prepare(n);

  // 4. axe and width first, while every question waits.
  for (const width of [320, 1280]) {
    for (const path of ["/l/default/item/1", "/decision"]) {
      await page.setViewportSize({ width, height: 800 });
      await page.goto(`${base}${path}`);
      const result = await new AxeBuilder({ page })
        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
        .analyze();
      check(result.violations.length === 0, `${path} at ${width} px: axe-core finds no violation (${JSON.stringify(result.violations.map((v) => v.id))})`);
      const wide = await page.evaluate(() => [document.documentElement.scrollWidth, window.innerWidth]);
      check(wide[0] <= wide[1], `${path} at ${width} px: no sideways scroll (${wide[0]} of ${wide[1]})`);
    }
  }
  await page.setViewportSize({ width: 1280, height: 900 });

  // 1. Keyboard.
  await page.goto(`${base}/l/default/item/1`);
  check((await page.locator("form.answer").count()) === 2, "two waiting questions, two forms");
  const first = page.locator("form.answer textarea").first();
  const firstId = await first.getAttribute("id");
  await page.evaluate(() => document.activeElement?.blur());
  let reached = false;
  for (let i = 0; i < 200 && !reached; i++) {
    await page.keyboard.press("Tab");
    reached = await page.evaluate((id) => document.activeElement?.id === id, firstId);
  }
  check(reached, "Tab reaches the first answer's text box");
  await page.keyboard.type("Keep it for one release.");
  await page.keyboard.press("Tab");
  const onButton = await page.evaluate(() => document.activeElement?.textContent?.trim());
  check(onButton === "Answer", `the next Tab is the Answer button (${onButton})`);
  await page.keyboard.press("Enter");
  check(
    await until(async () => (await page.locator("#item").innerText()).includes("answered by"), 10_000),
    "sent by keyboard: the question says who answered",
  );
  check((await page.locator("form.answer").count()) === 1, "its form is gone, the other's stays");

  // 2. Two tabs on item 2.
  const tabA = page;
  const tabB = await context.newPage();
  await tabA.goto(`${base}/l/default/item/2`);
  await tabB.goto(`${base}/l/default/item/2`);
  await tabA.locator("form.answer textarea").nth(1).fill("Tab A's answer");
  const comment = tabA.locator('#item form textarea[name="content"]:not(form.answer textarea)').first();
  const hasComment = (await comment.count()) > 0;
  if (hasComment) await comment.fill("Tab A's comment");
  await tabA.locator("form.answer textarea").nth(1).focus();
  await tabB.locator("form.answer textarea").nth(1).fill("Tab B wins");
  await tabB.locator("form.answer button").nth(1).click();
  await until(async () => (await tabB.locator("#item").innerText()).includes("answered by"), 10_000);
  const statusA = async (text) => (await tabA.locator("#status").innerText()).includes(text);
  check(await until(() => statusA("This item changed.")), "tab A holds the update and says the item changed");
  check((await tabA.locator("form.answer textarea").nth(1).inputValue()) === "Tab A's answer", "tab A's typed answer survives the live update");
  check(await tabA.evaluate(() => document.activeElement?.tagName === "TEXTAREA"), "focus stays in tab A's box");
  if (hasComment) check((await comment.inputValue()) === "Tab A's comment", "tab A's comment survives the live update");
  await tabA.locator("form.answer button").nth(1).click();
  check(
    await until(async () => /answered by/.test(await tabA.locator("#status").innerText()), 10_000),
    "tab A's answer is refused, naming who answered",
  );
  check((await tabA.locator("form.answer textarea").nth(1).inputValue()) === "Tab A's answer", "the refused text is still in its box");

  // 3. Sending one form keeps another's text.
  await tabA.goto(`${base}/l/default/item/3`);
  await tabA.locator("form.answer textarea").nth(1).fill("Kept across the swap");
  await tabA.locator("form.answer textarea").first().fill("Sent");
  await tabA.locator("form.answer button").first().click();
  await until(async () => (await tabA.locator("form.answer").count()) === 1, 10_000);
  check(
    (await tabA.locator("form.answer textarea").first().inputValue()) === "Kept across the swap",
    "the second question's unsent text survives the first answer's swap",
  );

  // 5. Rework 2: the item's live update.
  await act({ _ledger: "default", _action: "append", content: "Rename the table" });
  await act({ _ledger: "default", _action: "append", content: "Another item" });
  const live = page;
  await live.goto(`${base}/l/default/item/4`);
  check((await live.locator("#item-edit").count()) === 1, "item 4's card has the edit form");
  await live.evaluate(() => document.activeElement?.blur());
  const spoken = async (text) =>
    await live.evaluate((text) => Array.from(document.querySelectorAll("#status p")).filter((p) => p.textContent === text).length, text);
  const card = live.locator("#item");
  const mark = async () => await live.evaluate(() => { document.getElementById("item").dataset.testMark = "kept"; });
  const marked = async () => await live.evaluate(() => document.getElementById("item")?.dataset.testMark === "kept");
  const commentOn = async (n, text) => await act({ _ledger: "default", _action: "comment", item: String(n), content: text });
  const commentBox = live.locator("#comment-content");
  const UPDATED = "This item was updated.";
  const TYPED = "This item changed. The new version shows when you send or clear what you typed.";
  const FOCUS = "This item changed. The new version shows when you leave the form.";

  // a.
  await commentOn(4, "First word on item 4");
  check(await until(async () => (await card.innerText()).includes("First word on item 4")), "5a: a comment on this item shows without a reload");
  await sleep(20_000);
  check((await spoken(UPDATED)) === 1, `5a: "${UPDATED}" is said once (${await spoken(UPDATED)})`);
  check((await spoken(TYPED)) + (await spoken(FOCUS)) === 0, "5a: an untouched page is not held");

  // b.
  await mark();
  for (const n of [1, 2, 3]) await commentOn(5, `Elsewhere ${n}`);
  await sleep(POLL_WAIT);
  check(await marked(), "5b: three comments on another item do not redraw the card");
  check((await spoken(UPDATED)) === 1, "5b: and say nothing");

  // c.
  await commentBox.fill("Half a thought");
  for (const n of [4, 5, 6]) await commentOn(5, `Elsewhere ${n}`);
  await sleep(POLL_WAIT);
  check((await spoken(TYPED)) + (await spoken(FOCUS)) === 0, "5c: with text typed, comments on another item say nothing");
  await commentOn(4, "Second word on item 4");
  check(await until(async () => (await spoken(TYPED)) === 1), `5c: "${TYPED}" is said for this item`);
  await sleep(20_000);
  check((await spoken(TYPED)) === 1, "5c: once");
  check(await marked(), "5c: the card is held");
  check((await commentBox.inputValue()) === "Half a thought", "5c: the typed text stays");
  await commentBox.fill("");
  check(await until(async () => (await card.innerText()).includes("Second word on item 4"), 10_000), "5c: clearing the text shows the new version");
  check(await live.evaluate(() => document.activeElement?.matches?.("#item textarea") ?? false), "5c: focus is back in the box");

  // d.
  await live.evaluate(() => document.activeElement?.blur());
  await live.locator("#item-edit summary").click();
  await live.evaluate(() => document.activeElement?.blur());
  check(await live.evaluate(() => document.getElementById("item-edit").open), "5d: the edit section is open");
  await mark();
  await commentOn(4, "Third word on item 4");
  check(await until(async () => (await card.innerText()).includes("Third word on item 4")), "5d: a live redraw");
  check(!(await marked()) && await live.evaluate(() => document.getElementById("item-edit").open), "5d: the edit section stays open across it");
  await commentBox.fill("Sent from the page");
  await commentBox.locator("xpath=ancestor::form").locator("button[type=submit]").click();
  check(await until(async () => (await card.innerText()).includes("Sent from the page"), 10_000), "5d: the comment form is sent");
  check(await live.evaluate(() => document.getElementById("item-edit")?.open === true), "5d: the edit section stays open across that swap");
} finally {
  await browser.close();
  server.kill();
  await server.status;
}
if (failures.length) {
  console.error(`${failures.length} failed`);
  Deno.exit(1);
}
