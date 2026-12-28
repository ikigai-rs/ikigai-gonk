// A private, short home even on macOS, where TMPDIR plus a test name and
// /data/gonk.sock can reach the 104-byte Unix socket limit.
export async function scratchGonk(binary = Deno.args[0] ?? "target/debug/ikigai-gonk") {
  const scratch = await Deno.makeTempDir({ dir: "/tmp", prefix: "gonk-" });
  const port = 20000 + Math.floor(Math.random() * 20000);
  const homes = ["--config-home", `${scratch}/config`, "--data-home", `${scratch}/data`];
  await Deno.mkdir(`${scratch}/config`);
  // The secret store also uses HOME. Keep it local to this test for both commands.
  const env = { HOME: scratch };
  let server;
  let output;
  let stopping = false;

  async function invite(...args) {
    const result = await new Deno.Command(binary, {
      args: ["passkey", "invite", ...args, ...homes],
      env,
    }).output();
    const said = new TextDecoder().decode(result.stdout);
    if (!result.success) throw new Error(said + new TextDecoder().decode(result.stderr));
    return said.match(/http:\/\/\S*#invite=\S+/)[0];
  }

  async function start(settings = "") {
    await Deno.writeTextFile(`${scratch}/config/config.toml`, `gonk.port = ${port}\n${settings}`);
    server = new Deno.Command(binary, {
      args: [...homes, "--no-quic", "--no-backup"],
      env,
      stdout: "null",
      stderr: "piped",
    }).spawn();
    // Drain stderr immediately so a busy server cannot block on a full pipe.
    output = server.output().then((result) => {
      if (!stopping) console.error(new TextDecoder().decode(result.stderr));
      return result;
    });

    const base = `http://localhost:${port}`;
    for (let tries = 0;; tries++) {
      try {
        await (await fetch(`${base}/`)).body?.cancel();
        return base;
      } catch (error) {
        if (tries >= 100) throw error;
        const exit = await Promise.race([output, new Promise((done) => setTimeout(done, 100))]);
        if (exit) throw new Error(`gonk stopped before answering ${base} (exit ${exit.code})`);
      }
    }
  }

  async function stop() {
    if (server) {
      stopping = true;
      try {
        server.kill();
      } catch (error) {
        // Deno throws TypeError when the child has already exited.
        if (!(error instanceof TypeError || error instanceof Deno.errors.NotFound)) throw error;
      }
      await output;
    }
    await Deno.remove(scratch, { recursive: true });
  }

  return { scratch, start, invite, stop };
}
