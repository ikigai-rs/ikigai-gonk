// Run after `cargo build`, from the repository root:
// deno run -A tests/browser/public_invite_5369.mjs [target/debug/ikigai-gonk]
//
// Ledger #5369: the whole public-invite path, with nothing faked but the passkey's hardware.
// A real gonk with `gonk.http.public_origin` and `gonk.http.public_bind`, a small TLS proxy in
// front of the public port (as `tailscale serve` is), and `ikigai-gonk passkey invite` for a
// NEW name that holds one ledger. A fresh browser with Chromium's virtual authenticator opens
// the printed public link, creates the passkey, reads that ledger, writes one comment, signs out
// and signs in again. The same link a second time, and an expired one, are refused in plain
// words that name no one. The new person can neither read nor see a second ledger.
//
// The certificate and key are made here, in a scratch directory, by `openssl`, and removed at
// the end; Chromium trusts the one key by its SPKI hash and resolves the made-up host to
// loopback. Nothing secret is committed. Exits non-zero on any failure.
import { chromium } from "npm:playwright@1.64.0";
import { AxeBuilder } from "npm:@axe-core/playwright@4.13.0";
import assert from "node:assert/strict";
import { signedAct } from "./signed_act.mjs";

const binary = Deno.args[0] ?? "target/debug/ikigai-gonk";
const free = () => {
  const listener = Deno.listen({ hostname: "127.0.0.1", port: 0 });
  const port = listener.addr.port;
  listener.close();
  return port;
};
const [port, publicPort, proxyPort] = [free(), free(), free()];
const HOST = "gonk.test";
const ORIGIN = `https://${HOST}:${proxyPort}`;
// ★ A short scratch path: macOS refuses a Unix socket path of 104 bytes or more, and gonk then
// exits (ledger #5365). `/tmp` keeps it short; the directory itself is the owner's alone.
const scratch = await Deno.makeTempDir({ dir: "/tmp", prefix: "g5369-" });
const socket = `${scratch}/s.sock`;
assert.ok(new TextEncoder().encode(socket).length < 104, `socket path too long: ${socket}`);
await Deno.mkdir(`${scratch}/config`);
await Deno.writeTextFile(
  `${scratch}/config/config.toml`,
  `gonk.port = ${port}\ngonk.socket = "${socket}"\n` +
    `gonk.http.public_origin = "${ORIGIN}"\ngonk.http.public_bind = "127.0.0.1:${publicPort}"\n`,
);
const homes = ["--config-home", `${scratch}/config`, "--data-home", `${scratch}/data`];
const decode = (bytes) => new TextDecoder().decode(bytes);

// The test's own certificate, for the made-up host, valid one day. `named_curve` is for macOS's
// own `openssl` (LibreSSL), which otherwise writes the curve's parameters out in full, a key
// `Deno.listenTls` refuses as a mismatch.
const run = async (command, args, stdin) => {
  const child = new Deno.Command(command, { args, stdin: stdin ? "piped" : "null", stdout: "piped", stderr: "piped" })
    .spawn();
  if (stdin) {
    const writer = child.stdin.getWriter();
    await writer.write(stdin);
    await writer.close();
  }
  const out = await child.output();
  assert.ok(out.success, `${command} ${args.join(" ")}: ${decode(out.stderr)}`);
  return out.stdout;
};
const [certPath, keyPath] = [`${scratch}/cert.pem`, `${scratch}/key.pem`];
await run("openssl", [
  "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1",
  "-pkeyopt", "ec_param_enc:named_curve", "-nodes", "-days", "1", "-subj", `/CN=${HOST}`, "-addext", `subjectAltName=DNS:${HOST}`, "-keyout", keyPath, "-out", certPath,
]);
const publicKey = await run("openssl", ["x509", "-in", certPath, "-pubkey", "-noout"]);
const der = await run("openssl", ["pkey", "-pubin", "-outform", "der"], publicKey);
const spki = btoa(String.fromCharCode(...new Uint8Array(await crypto.subtle.digest("SHA-256", der))));

// The proxy: TLS in on `proxyPort`, the same bytes out to gonk's public port, as a TLS
// terminator in front of gonk forwards them. It changes no header.
const proxy = Deno.listenTls({
  hostname: "127.0.0.1",
  port: proxyPort,
  cert: await Deno.readTextFile(certPath),
  key: await Deno.readTextFile(keyPath),
});
const tunnels = new Set();
(async () => {
  for await (const inbound of proxy) {
    (async () => {
      let outbound;
      try {
        outbound = await Deno.connect({ hostname: "127.0.0.1", port: publicPort });
      } catch {
        inbound.close();
        return;
      }
      tunnels.add(inbound);
      tunnels.add(outbound);
      const close = () => {
        for (const c of [inbound, outbound]) {
          try {
            c.close();
          } catch { /* already closed */ }
          tunnels.delete(c);
        }
      };
      await Promise.allSettled([
        inbound.readable.pipeTo(outbound.writable, { preventClose: false }),
        outbound.readable.pipeTo(inbound.writable, { preventClose: false }),
      ]);
      close();
    })();
  }
})().catch(() => {});

const server = new Deno.Command(binary, {
  args: [...homes, "--no-quic", "--no-backup"],
  stdout: "null",
  stderr: "piped",
}).spawn();

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const browser = await chromium.launch({
  args: [`--host-resolver-rules=MAP ${HOST} 127.0.0.1`, `--ignore-certificate-errors-spki-list=${spki}`],
});
const failures = [];
const check = (ok, said) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${said}`);
  if (!ok) failures.push(said);
};
const AXE_TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];
const axe = async (page, where) => {
  const result = await new AxeBuilder({ page }).withTags(AXE_TAGS).analyze();
  check(result.violations.length === 0, `${where}: axe-core finds no violation ${JSON.stringify(result.violations.map((v) => v.id))}`);
};

// `ikigai-gonk passkey invite …`: what it printed, and the local and public links in it.
async function invite(...args) {
  const out = await new Deno.Command(binary, { args: ["passkey", "invite", ...args, ...homes] }).output();
  const said = decode(out.stdout);
  assert.ok(out.success, said + decode(out.stderr));
  return {
    said,
    local: said.match(/http:\/\/localhost:\d+\/#invite=\S+/)?.[0],
    public: said.match(/https:\/\/\S*#invite=\S+/)?.[0],
  };
}

// A fresh browser context (nothing stored, as on a stranger's phone) with a virtual passkey.
async function fresh() {
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const cdp = await context.newCDPSession(page);
  await cdp.send("WebAuthn.enable");
  const { authenticatorId } = await cdp.send("WebAuthn.addVirtualAuthenticator", {
    options: {
      protocol: "ctap2",
      transport: "internal",
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });
  const credentials = async () => (await cdp.send("WebAuthn.getCredentials", { authenticatorId })).credentials;
  return { context, page, errors, credentials };
}

// Open an invite link, create the passkey, and wait for the page's answer: ok or error.
async function enrol(page, link, label) {
  await page.goto(link);
  await page.locator("#enrol-form").waitFor();
  await page.fill("#enrol-label", label);
  await page.locator("#enrol-form button[type=submit]").click();
  const flash = page.locator("#status .flash.ok, #status .flash.error");
  await flash.first().waitFor({ timeout: 15000 });
  return {
    ok: (await page.locator("#status .flash.ok").count()) > 0,
    said: (await page.locator("#status").innerText()).trim(),
  };
}

try {
  const base = `http://localhost:${port}`;
  for (let tries = 0;; tries++) {
    try {
      await (await fetch(`${base}/`)).body?.cancel();
      break;
    } catch (error) {
      if (tries >= 100) {
        server.kill("SIGTERM");
        throw new Error(`gonk did not start: ${error}\n${decode((await server.output()).stderr)}`);
      }
      await sleep(100);
    }
  }
  console.log(`Chromium ${browser.version()}, gonk at ${base}, public ${ORIGIN} through the test's TLS proxy`);

  // The expired invite is made first, with the shortest life the command allows (one minute),
  // so the rest of the test runs while it lapses.
  const late = await invite("stranger-late", "--ledger", "team=write", "--minutes", "1");
  const lateAt = Date.now();
  check(!!late.public, `the one-minute invite prints a public link too`);

  // The box's owner: two ledgers, one item in each, written through the local door.
  const owner = await invite("owner", "--ledger", "team=delete", "--ledger", "vault=delete");
  const boss = await fresh();
  const made = await enrol(boss.page, owner.local, "owner laptop");
  assert.ok(made.ok, made.said);
  await boss.page.locator("#auth-login").click();
  await boss.page.locator("#auth-who").waitFor();
  const act = signedAct(await boss.context.newPage(), base);
  await act({ _ledger: "team", _action: "append", content: "Plan the launch party" });
  await act({ _ledger: "vault", _action: "append", content: "Salaries for next year" });

  // 1. The invite for a NEW name that holds one ledger, from the command line.
  const dana = await invite("dana", "--ledger", "team=write");
  check(dana.public?.startsWith(`${ORIGIN}/#invite=`), `the invite prints the public link: ${dana.public}`);
  console.log(dana.said.trimEnd().split("\n").map((line) => `     | ${line}`).join("\n"));

  // 2. A stranger's browser: the public link, a passkey, the ledger, one comment.
  const phone = await fresh();
  const page = phone.page;
  const enrolled = await enrol(page, dana.public, "dana phone");
  check(enrolled.ok, `the passkey is created at the public origin: "${enrolled.said}"`);
  check(new URL(page.url()).origin === ORIGIN, `the page is the public origin (${new URL(page.url()).origin})`);
  const [credential] = await phone.credentials();
  check(credential?.rpId === HOST, `the passkey belongs to ${HOST} (${credential?.rpId})`);
  await page.locator("#auth-login").click();
  await page.locator("#auth-who").waitFor();
  const who = (await page.locator("#auth-who").textContent()).trim();
  check(who === "Signed in as dana phone, grant dana", `signed in: "${who}"`);
  const cookies = await phone.context.cookies(ORIGIN);
  check(cookies.some((c) => c.name === "gonk_session" && c.secure && c.httpOnly), "a Secure, HttpOnly session cookie");

  const listing = await page.goto(`${ORIGIN}/l/team`);
  check(listing.status() === 200, `the team ledger answers ${listing.status()}`);
  check((await page.locator("main").innerText()).includes("Plan the launch party"), "the team ledger lists its item");

  await page.goto(`${ORIGIN}/l/team/item/1`);
  await page.fill("#comment-content", "Count me in, I can bring the speakers.");
  await page.locator("form:has(#comment-content) button[type=submit]").click();
  await page.locator(".comment-list li.comment", { hasText: "I can bring the speakers" }).waitFor({ timeout: 10000 });
  await page.reload();
  const comments = await page.locator(".comment-list li.comment").allInnerTexts();
  check(comments.some((c) => c.includes("I can bring the speakers")), "the comment is written and stays after a reload");
  await axe(page, "the item page at the public origin, signed in");

  // 4. The second ledger: neither read nor listed.
  const vault = await page.goto(`${ORIGIN}/l/vault`);
  const vaultText = await page.locator("body").innerText();
  check(vault.status() >= 400, `the vault ledger is refused (${vault.status()})`);
  check(!vaultText.includes("Salaries"), "the vault ledger's item is not on the refusal");
  const vaultItem = await page.goto(`${ORIGIN}/l/vault/item/1`);
  check(vaultItem.status() >= 400 && !(await page.locator("body").innerText()).includes("Salaries"),
    `the vault ledger's item is refused (${vaultItem.status()})`);
  for (const path of ["/l", "/l/team"]) {
    await page.goto(`${ORIGIN}${path}`);
    const html = await page.content();
    check(!/vault/i.test(html), `${path} does not name the vault ledger`);
  }
  await page.goto(`${ORIGIN}/l`);
  const rows = await page.locator("main").innerText();
  check(rows.includes("team"), "the ledgers page lists team");

  // 2, continued. Sign out, and sign in again with the same passkey.
  await page.goto(`${ORIGIN}/l/team`);
  const reloaded = page.waitForEvent("load");
  await page.locator("#auth-logout").click();
  await reloaded;
  await page.locator("#auth-login").waitFor();
  check(await page.locator("#auth-who").isHidden(), "signed out: no name in the header");
  const signedOut = await page.goto(`${ORIGIN}/l/team`);
  check(signedOut.status() >= 400 || !(await page.locator("main").innerText()).includes("Plan the launch party"),
    `signed out, the public origin shows the ledger to no one (${signedOut.status()})`);
  await page.locator("#auth-login").click();
  await page.locator("#auth-who").waitFor();
  check((await page.locator("#auth-who").textContent()).trim() === "Signed in as dana phone, grant dana",
    "signed in again with the same passkey");
  await page.goto(`${ORIGIN}/l/team`);
  check((await page.locator("main").innerText()).includes("Plan the launch party"), "and reads the ledger again");
  check(phone.errors.length === 0, `no page error: ${JSON.stringify(phone.errors)}`);

  // 3. The same link again, in another fresh browser: refused before the passkey sheet opens,
  // in words that name no one. A code that was never issued gets the very same words, so the
  // answer tells nobody whether a name, or even an invite, exists.
  const USED = "Could not create the passkey: this invite is not valid — it was never issued, or it has been used";
  const again = await fresh();
  const reused = await enrol(again.page, dana.public, "someone else");
  check(!reused.ok && reused.said === USED, `the used link is refused: "${reused.said}"`);
  check((await again.credentials()).length === 0, "no passkey was minted for the used link");
  await axe(again.page, "the used-invite refusal");
  const never = await fresh();
  const made_up = await enrol(never.page, `${ORIGIN}/#invite=${"x".repeat(43)}`, "someone else");
  check(made_up.said === reused.said, `a never-issued code reads the same: "${made_up.said}"`);

  // 3. The expired link.
  const wait = lateAt + 62_000 - Date.now();
  if (wait > 0) {
    console.log(`     … waiting ${Math.ceil(wait / 1000)} s for the one-minute invite to expire`);
    await sleep(wait);
  }
  const EXPIRED = "Could not create the passkey: this invite has expired — ask the person who sent it to you for a new one";
  const old = await fresh();
  const expired = await enrol(old.page, late.public, "late phone");
  check(!expired.ok && expired.said === EXPIRED, `the expired link is refused: "${expired.said}"`);
  await axe(old.page, "the expired-invite refusal");
  for (const [name, said] of [["used", reused.said], ["expired", expired.said]]) {
    check(!/dana|stranger-late|owner|grant|urn:|ikigai-gonk/.test(said), `the ${name} refusal names no one and no command`);
  }
  // Refusing an expired invite removes it, so a second try is told what a spent one is. In a
  // fresh browser: opening the same link in the same page does not reload it, and the first
  // refusal would still be on the page to be read as the second.
  const later = await fresh();
  const expiredAgain = await enrol(later.page, late.public, "late phone 2");
  check(!expiredAgain.ok && expiredAgain.said === USED, `the expired link, tried again, is no longer valid: "${expiredAgain.said}"`);
  // Expiry is checked when the passkey is enrolled, after the browser has made it, so the
  // stranger's authenticator keeps a passkey this gonk never took. Recorded, not asserted.
  console.log(`     note: the expired link left ${(await old.credentials()).length} unused passkey(s) on the authenticator`);
} finally {
  await browser.close();
  server.kill("SIGTERM");
  await server.status;
  proxy.close();
  for (const c of tunnels) {
    try {
      c.close();
    } catch { /* already closed */ }
  }
  await Deno.remove(scratch, { recursive: true });
}

if (failures.length) {
  console.log(`${failures.length} failed`);
  Deno.exit(1);
}
console.log("all passed");
Deno.exit(0);
