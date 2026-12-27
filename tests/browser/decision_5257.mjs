// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/decision_5257.mjs [target/debug/ikigai-gonk]
//
// Ledger #5269 (the design's build item 2, docs/design/decision-page.md, named for its ledger
// #5257), over a scratch gonk and a virtual passkey that may close items in `default`:
//
// 1. `/decision` at 320 and 1280 CSS px, in every theme (auto, light, dark, high contrast) under
//    the system's light and dark, with scripts on and off: no sideways scroll, and Tab reaches
//    every link in the page's section in reading order;
// 2. at the top with focus outside the list, a write to the ledger elsewhere is swapped in on
//    the next poll and "This page was updated." is said;
// 3. scrolled past the first row, a write is HELD: "The list changed." is said, the new row is
//    not drawn, focus does not move and the row being read does not move. Back at the top, the
//    held change shows.
// 4. a write that changes nothing the page lists (a comment on an unlisted item) swaps nothing
//    and says nothing, at the top and scrolled (ledger #5269's rework, point 2);
// 5. a change made after the page was drawn and before its first poll is shown (point 4);
// 6. one held change, then two writes the page does not list, one more real change and a
//    redraw whose fetch fails: "The list changed." is added to `#status` once (counted by a
//    MutationObserver), and back at the top both held changes show (rework 2, point 1).
//
// Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import assert from "node:assert/strict";
import { signedAct } from "./signed_act.mjs";

const binary = Deno.args[0] ?? "target/debug/ikigai-gonk";
const port = 20000 + Math.floor(Math.random() * 20000);
const scratch = await Deno.makeTempDir({ prefix: "gonk-decision-" });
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
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error" && !/status of (304|403|404)|ERR_FAILED/.test(message.text())) {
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

  const writer = await context.newPage();
  const act = signedAct(writer, base);
  // Twenty-two items; items 3 to 22 labeled, one with an unbroken 100-character title, so the
  // list is longer than the window and a word wider than 320 px is in it. Items 1 and 2, filed
  // first, are labeled later: each then ranks first (the earliest date), above every row.
  for (let n = 1; n <= 22; n++) {
    const title = n === 7 ? "x".repeat(100) : n === 1 ? "Arrived while scrolled" : n === 2 ? "Arrived at the top" : `Decide thing number ${n}`;
    await act({ _ledger: "default", _action: "append", content: title });
  }
  // Items 23 and 24, never labeled at first: 23 is commented on (a write the page does not list),
  // 24 is labeled before the page's first poll.
  await act({ _ledger: "default", _action: "append", content: "Never listed" });
  await act({ _ledger: "default", _action: "append", content: "Labeled before the first poll" });
  // Items 25 and 26: labeled while the reader is scrolled, in part 6.
  await act({ _ledger: "default", _action: "append", content: "Held first" });
  await act({ _ledger: "default", _action: "append", content: "Held second" });
  for (let n = 3; n <= 22; n++) {
    await act({ _ledger: "default", _action: "label", item: String(n), content: "needs-person" });
  }

  // 1. Layout and keyboard, scripts on and off.
  const state = await context.storageState();
  for (const scripts of [true, false]) {
    for (const scheme of ["light", "dark"]) {
      const ctx = await browser.newContext({ javaScriptEnabled: scripts, colorScheme: scheme, storageState: state });
      const view = await ctx.newPage();
      for (const width of [320, 1280]) {
        await view.setViewportSize({ width, height: 800 });
        for (const theme of ["auto", "light", "dark", "high-contrast"]) {
          const label = `${width} px, ${theme} under ${scheme}, scripts ${scripts ? "on" : "off"}`;
          await view.goto(`${base}/decision?theme=${theme}`);
          const rows = await view.locator("#decision .decision-row").count();
          check(rows === 20, `${label}: 20 rows (${rows})`);
          const wide = await view.evaluate(() => [document.documentElement.scrollWidth, window.innerWidth]);
          check(wide[0] <= wide[1], `${label}: no sideways scroll (${wide[0]} of ${wide[1]})`);
          // Tab from the heading: every link in the section, in reading order.
          const links = await view.evaluate(() =>
            Array.from(document.querySelectorAll("#decision a[href]")).map((a) => a.textContent)
          );
          await view.evaluate(() => {
            const h1 = document.getElementById("decision-title");
            h1.tabIndex = -1;
            h1.focus();
          });
          const reached = [];
          for (let i = 0; i < links.length; i++) {
            await view.keyboard.press("Tab");
            reached.push(await view.evaluate(() => document.activeElement.closest("#decision") ? document.activeElement.textContent : null));
          }
          check(
            JSON.stringify(reached) === JSON.stringify(links),
            `${label}: Tab reaches the section's ${links.length} links in reading order`,
          );
        }
      }
      await ctx.close();
    }
  }

  // 2. At the top, focus outside the list: a write is swapped in.
  await page.setViewportSize({ width: 1280, height: 600 });
  const tokenAsks = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/rev/decision") tokenAsks.push(Date.now());
  });
  await page.goto(`${base}/decision`);
  await page.locator("#decision .decision-row").first().waitFor();
  await until(async () => tokenAsks.length > 0, 5_000);
  await sleep(500);
  const statusSays = async (text) => (await page.locator("#status").innerText()).includes(text);
  await act({ _ledger: "default", _action: "label", item: "2", content: "needs-person" });
  check(
    await until(async () => (await page.locator("#decision").innerText()).includes("Arrived at the top")),
    "at the top, a write elsewhere is swapped in",
  );
  check(await until(() => statusSays("This page was updated."), 5_000), "and 'This page was updated.' is said");

  // 3. Scrolled past the first row: held, said, nothing moves.
  await page.evaluate(() => {
    const rows = document.querySelectorAll("#decision .decision-row");
    rows[8].scrollIntoView({ block: "start" });
    window.scrollBy(0, -40);
    document.activeElement?.blur();
  });
  const reading = async () =>
    await page.evaluate(() => {
      const rows = Array.from(document.querySelectorAll("#decision .decision-row"));
      const row = rows[8];
      return { top: Math.round(row.getBoundingClientRect().top), text: row.textContent, focus: document.activeElement?.tagName };
    });
  const before = await reading();
  check(before.top > 0, `the row being read is in view (${before.top})`);
  const asksBefore = tokenAsks.length;
  await act({ _ledger: "default", _action: "label", item: "1", content: "needs-person" });
  check(await until(() => statusSays("The list changed.")), "scrolled, the change is held and said");
  check(tokenAsks.length > asksBefore, "the token was asked after the write");
  const after = await reading();
  check(!(await page.locator("#decision").innerText()).includes("Arrived while scrolled"), "the new row is not drawn");
  check(after.top === before.top, `the row being read did not move (${before.top} then ${after.top})`);
  check(after.text === before.text, "it is the same row");
  check(after.focus === before.focus, `focus did not move (${before.focus} then ${after.focus})`);

  // Back at the top, the held change shows.
  await page.evaluate(() => window.scrollTo(0, 0));
  check(
    await until(async () => (await page.locator("#decision").innerText()).includes("Arrived while scrolled"), 10_000),
    "back at the top, the held change shows",
  );

  // 4. A write that changes nothing listed: no swap, no sentence, at the top and scrolled.
  for (const scrolled of [false, true]) {
    const where = scrolled ? "scrolled" : "at the top";
    await page.goto(`${base}/decision`);
    await page.locator("#decision .decision-row").first().waitFor();
    await page.evaluate((scrolled) => {
      document.getElementById("decision").dataset.mark = "drawn";
      document.getElementById("status").textContent = "";
      if (scrolled) document.querySelectorAll("#decision .decision-row")[8].scrollIntoView({ block: "start" });
    }, scrolled);
    const asked = tokenAsks.length;
    await act({ _ledger: "default", _action: "comment", item: "23", content: `A remark, ${where}.` });
    // Two polls after the write.
    await until(async () => tokenAsks.length >= asked + 2);
    await sleep(1_500);
    const kept = await page.evaluate(() => [document.getElementById("decision")?.dataset.mark, document.getElementById("status").textContent]);
    check(tokenAsks.length >= asked + 2, `${where}: the token was asked twice after the write`);
    check(kept[0] === "drawn", `${where}: a write that changes nothing listed swaps nothing`);
    check(!/updated|changed|waiting/.test(kept[1]), `${where}: and says nothing (${JSON.stringify(kept[1])})`);
  }

  // 5. A change between the page's draw and its first poll is shown: the first token ask is held
  // until the write has landed.
  let firstAsk = true;
  let released;
  const landed = new Promise((done) => (released = done));
  await page.route("**/rev/decision", async (route) => {
    if (firstAsk) {
      firstAsk = false;
      await landed;
    }
    await route.continue();
  });
  await page.goto(`${base}/decision`);
  await page.locator("#decision .decision-row").first().waitFor();
  await act({ _ledger: "default", _action: "label", item: "24", content: "needs-person" });
  released();
  check(
    await until(async () => (await page.locator("#decision").innerText()).includes("Labeled before the first poll")),
    "a change made before the first poll is shown",
  );
  await page.unroute("**/rev/decision");

  // 6. Said once per hold: a held change, two unlisted writes, a second real change and a failed
  // redraw add one sentence to `#status`, and the held changes are not forgotten.
  await page.goto(`${base}/decision`);
  await page.locator("#decision .decision-row").first().waitFor();
  await page.evaluate(() => {
    window.heldSaid = 0;
    new MutationObserver((records) => {
      for (const record of records) {
        for (const node of record.addedNodes) {
          if ((node.textContent || "").includes("The list changed.")) window.heldSaid++;
        }
      }
    }).observe(document.getElementById("status"), { childList: true, subtree: true });
    document.querySelectorAll("#decision .decision-row")[8].scrollIntoView({ block: "start" });
    window.scrollBy(0, -40);
    document.activeElement?.blur();
  });
  const heldSaid = () => page.evaluate(() => window.heldSaid);
  const twoPolls = async () => {
    const asked = tokenAsks.length;
    await until(async () => tokenAsks.length >= asked + 2);
    await sleep(1_500);
  };
  await act({ _ledger: "default", _action: "label", item: "25", content: "needs-person" });
  check(await until(async () => (await heldSaid()) >= 1), "held: the change is said");
  for (const n of [1, 2]) {
    await act({ _ledger: "default", _action: "comment", item: "23", content: `Unlisted remark ${n}.` });
    await twoPolls();
  }
  check((await heldSaid()) === 1, `two unlisted writes during the hold say nothing more (${await heldSaid()})`);
  await act({ _ledger: "default", _action: "label", item: "26", content: "needs-person" });
  await twoPolls();
  check((await heldSaid()) === 1, `a second real change during the hold says nothing more (${await heldSaid()})`);
  // A redraw whose fetch fails: the change stays held.
  let failedRows = 0;
  await page.route("**/decision/rows", async (route) => {
    failedRows++;
    await route.abort();
  });
  await act({ _ledger: "default", _action: "comment", item: "23", content: "Unlisted remark 3." });
  await until(async () => failedRows > 0);
  await page.unroute("**/decision/rows");
  check(failedRows > 0, `a redraw's fetch failed during the hold (${failedRows})`);
  const heldText = await page.locator("#decision").innerText();
  check(!heldText.includes("Held first") && !heldText.includes("Held second"), "the held rows are not drawn while scrolled");
  check((await heldSaid()) === 1, `said once in all (${await heldSaid()})`);
  await page.evaluate(() => window.scrollTo(0, 0));
  check(
    await until(async () => {
      const text = await page.locator("#decision").innerText();
      return text.includes("Held first") && text.includes("Held second");
    }, 10_000),
    "after the failed fetch, back at the top, both held changes show",
  );
  check((await heldSaid()) === 1, `and the hold's sentence was said once (${await heldSaid()})`);

  check(errors.length === 0, `no page errors: ${errors.join(" | ")}`);
  await context.close();
} catch (error) {
  failures.push(String(error?.stack ?? error));
  console.log(`FAIL ${error?.stack ?? error}`);
} finally {
  await browser.close();
  server.kill("SIGTERM");
  await server.status;
  await Deno.remove(scratch, { recursive: true }).catch(() => {});
}
if (failures.length) {
  console.log(`${failures.length} failed`);
  Deno.exit(1);
}
console.log("all passed");
