#!/usr/bin/env node
// Plays the author of an L-Council meeting over the HTTP API and measures how fluent it is.
//
//   node run.mjs --base http://127.0.0.1:PORT --scenario scenarios/<name>.json --out <dir>
//
//   --author script|persona   fixed steps (default) or an author model that reacts (see README)
//   --author-cmd "<cmd>"      the author model: prompt on stdin, JSON on stdout (default: claude -p --model sonnet)
//   --check-chars N           persona: check for a cut every N characters of a speech (120)
//   --author-timeout-s N      persona: one author-model call may take this long (180)
//   --meeting <id>            continue a meeting that exists (no create, no 會前閱讀); script and persona
//   --data <dir>              the server's data folder (LORECOUNCIL_DATA): also read queries.jsonl
//   --dry-run                 print every request that would be made; send nothing
//
// Exit code: 0 done, 2 stopped with a message (results are still written), 1 the driver broke.

import { resolve } from "node:path";
import { Driver } from "./lib/driver.mjs";
import { loadScenario, plan } from "./lib/scenario.mjs";
import { DEFAULT_CMD } from "./lib/author.mjs";
import { Stop, parseArgs } from "./lib/util.mjs";

const USAGE = `usage: node run.mjs --base http://127.0.0.1:PORT --scenario scenarios/<name>.json --out <dir>
       [--author script|persona] [--author-cmd "<cmd>"] [--check-chars 120] [--author-timeout-s 180]
       [--meeting <id>] [--data <server data dir>] [--dry-run]`;

async function main() {
  const args = parseArgs(process.argv.slice(2), ["dryRun", "help"]);
  if (args.help) { console.log(USAGE); return 0; }
  if (!args.scenario) throw new Stop(`--scenario is missing\n${USAGE}`);
  if (!args.dryRun && !args.base) throw new Stop(`--base is missing\n${USAGE}`);
  if (!args.dryRun && !args.out) throw new Stop(`--out is missing\n${USAGE}`);
  args.base ||= "http://127.0.0.1:<port>";
  args.author = args.author || "script";
  if (!["script", "persona"].includes(args.author)) throw new Stop(`--author is script or persona, not ${args.author}`);
  args.authorCmd = args.authorCmd || DEFAULT_CMD;
  const scenario = loadScenario(args.scenario);
  if (args.author === "persona" && !scenario.persona) throw new Stop(`${args.scenario} has no "persona" section: use --author script, or a persona scenario`);
  if (args.author === "script" && !scenario.steps.length) throw new Stop(`${args.scenario} has no "steps": use --author persona`);

  for (const w of scenario.warnings) console.error(`warning: ${scenario.name}: ${w}`);
  if (args.dryRun) {
    console.log(`# dry run: nothing is sent. scenario ${scenario.name} · author ${args.author}`);
    for (const l of plan(scenario, args.base, { persona: args.author === "persona", authorCmd: args.authorCmd, meeting: args.meeting || null })) console.log(l);
    return 0;
  }
  const driver = new Driver({ scenario, args, out: resolve(args.out) });
  const code = await driver.run();
  if (driver.metrics) {
    const t = driver.metrics.totals;
    console.error(`done: ${t.speeches} speeches in ${t.wall_s} s, first word median ${t.ttfw_median_ms ?? "—"} ms, worst ${t.ttfw_worst_ms ?? "—"} ms${driver.stopped ? `\nSTOPPED: ${driver.stopped}` : ""}`);
  }
  return code;
}

main().then((code) => process.exit(code), (e) => {
  if (e instanceof Stop) { console.error(e.message); process.exit(e.code); }
  console.error(e && e.stack ? e.stack : e);
  process.exit(1);
});
