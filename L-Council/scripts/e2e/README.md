# L-Council e2e driver

Plays the author of a real meeting over the HTTP API (no browser, no audio) and measures how fluent
the meeting is. Node 18 or newer, plain `.mjs`, no npm dependencies. The tools only talk to the
server you point them at; they never start a model themselves.

| File | What it is |
|---|---|
| `run.mjs` | The driver: creates a meeting, follows 會前閱讀 and the event stream, plays the author, writes the results. |
| `flaky-proxy.mjs` | An HTTP proxy that makes a network unstable but not dead (delay, drop, stall). |
| `fake-author.mjs` | A rule-based stand-in for the author model of the persona mode, for offline runs. |
| `scenarios/*.json` | The meetings: `nstc-baseline` (7 steps, the short one), `nstc-method`, `nstc-search`, their `-persona` versions, `walk`, `walk-persona`. |
| `scenarios/files/*.md` | Two synthetic files the nstc scenarios add to the meeting. |
| `scenarios/persona.md` | The author's persona (a placeholder to be replaced). |
| `lib/` | `driver` (the run), `room` (HTTP calls, event store, room state), `stream` (SSE reader), `analyze` (the numbers), `report` and `transcript` (the text outputs), `author` (the author model), `scenario`, `util`. |
| `test/` | `node --test test/`: the driver against a small mock server (`mock-server.mjs`), and the proxy. |

## Run a real meeting

Start the server separately, alone, on scratch folders, so no real app or real data is touched:

```sh
mkdir -p /path/to/scratch/lc-data /path/to/scratch/lc-cache
cp -R private-example/LoreCouncil/. /path/to/scratch/lc-data/          # the roles; never copy from private/
LORECOUNCIL_ALONE=1 LORECOUNCIL_DATA=/path/to/scratch/lc-data LORECOUNCIL_CACHE=/path/to/scratch/lc-cache \
  cargo run -p lc-server -- --port 18950
```

- `LORECOUNCIL_DATA`: the data folder (meetings, roles). `LORECOUNCIL_CACHE`: the cache folder (會前閱讀's
  jobs and downloads, the contents cache); without it the real `<OS data dir>/LoreCouncil` is used.
- `LORECOUNCIL_ALONE=1`: the real models and the network stay on, but nothing reaches another app: no
  import into a running L-Reader, no L-Paper (never found, never started), no card saved to L-Brain,
  no voice, no L-Echo, no port in ports.json. It refuses to start unless both folders above are set.
  It still reads the shared profile and the local model's shared registry (`<OS cache dir>/LoreForge`),
  like every Lore app. Add `LOREFORGE_NO_KEYCHAIN=1` for an unattended run: without it the first model
  call can stop on a macOS keychain prompt nobody answers (the run hangs in its first stage). Run the
  server from a copy of the binary (`cp target/debug/lc-server /path/to/scratch/`): another build into
  the same target folder replaces it, and the replacement may not know `LORECOUNCIL_ALONE`.

Then, from this folder:

```sh
node run.mjs --base http://127.0.0.1:18950 --scenario scenarios/nstc-method.json --out /path/to/scratch/run-1 \
  --data /path/to/scratch/lc-data
```

- `--meeting <id>` continues a meeting that exists (script and persona modes): nothing is created, no files
  are sent, there is no 會前閱讀; the driver reads the meeting and follows its events from now on. Times
  and numbers count from this run only, and a persona's author model sees only what happened in this run
  (the earlier talk is not given to it). Use it to go on after restarting the server, for example behind
  the flaky proxy; the same `--data` keeps `queries.jsonl` readable.
- `--dry-run` prints every request the run would make and sends nothing (`--base` may be left out).
- `--data` is the server's data folder. With it the driver also reads `meetings/<id>/queries.jsonl`
  (the seats' query requests are in no route or event, see below).
- Exit code 0 = done; 2 = stopped with a message (a stage that failed again after one resume, a seat
  that kept the turn for `limits.turn_timeout_s`, a step the server refused); the outputs are
  written in every case, so what happened up to then can be read.
- The files of `meeting.files` are sent as absolute paths: the server must be on the same machine.

### Scenario

```json
{
  "name": "…",
  "meeting": { "scene": "talk", "topic": null, "purpose": "…", "files": ["files/a.md"],
               "experts": [{ "name": "影像", "field": "影像處理" }], "clouds": {} },
  "prep": { "wait": true, "timeout_s": 3600 },
  "steps": [ { "say": "…" }, { "say": "…", "to": "expert-1" }, { "pick": "hands" },
             { "pick": "expert-2" }, { "search": "…" }, { "pause_s": 5 } ],
  "limits": { "turn_timeout_s": 300, "search_timeout_s": null, "interrupt_wait_s": 10,
              "settle_quiet_s": 20, "settle_max_s": 300 }
}
```

- `meeting.topic`: `null` = a meeting without a document (no `topic` in the create call; the files go
  to `POST /api/contents` first and their `contents` into the create call), `"first"` = the first paper
  of `GET /api/topics`, or `{ "app", "doc", "title" }`. `meeting.scene` defaults to `talk` (no document)
  or `revise`.
- Steps: `say` posts the author's words and waits until the round has settled (a seat spoke and the
  turn is back with the author, or every seat passed). `pick: "hands"` points at every raised hand still
  shown, one after another; `pick: "<seat id>"` points at that seat. `search` waits for the search
  person's answer. `pause_s` waits.
- Nothing is sent while a seat speaks. Two optional keys of a `say` step: `"interrupt": true` posts
  `…/interrupt` first and waits for the turn to come back; `"until": "first_word"` makes the step end at
  the first word of the first speaker (so the next step, with `interrupt`, cuts a speech that is going).
- A `say` with `to` asks nobody for a hand and lowers the hands that were up, so a `pick: "hands"`
  belongs after a `say` to everyone (the loader warns about the others).
- A round that does not settle within `turn_timeout_s` is recorded and the run goes on; the next
  request still waits for the turn to come back to the author, and the run stops (exit 2) if it never does.
- After the last step the driver waits until no seat is `asking` and no event came for
  `settle_quiet_s` (at most `settle_max_s`), then reads the meeting and `minutes.md`.

### The persona mode (an author that reacts)

`--author persona` (default `script`) replaces `steps` by a `persona` section:

```json
"persona": { "file": "persona.md", "agenda": ["what the author wants settled, in order …"],
             "stop": "the fixed point at which the author ends the meeting", "max_turns": 14, "searches": 2 }
```

After the 會前閱讀 and after every settled round the driver asks the author model for the next move
(`{"move": "say"|"pick"|"search"|"end", "text", "to", "seat", "why"}`), giving it the persona, the agenda,
the stop condition, the transcript so far, the raised hands, the seats still looking something up, and
the turns and searches left. An answer that is not usable is asked for once more; after that the run
goes on with `end` (and says so). A turn is one `say`, `pick` or `search` (a cut-in `say` too).

While a seat speaks, every `--check-chars` (120) new characters, and at most every 4 s, the author
model is asked a short second question: cut in now? (`{"cut", "say", "reason": "too_long"|"off_point"|"misread"|"none"}`).
On `cut: true` the driver posts `…/interrupt`, waits for the turn to come back, and posts the `say`
(at most two cuts in a row per move). Each check, each cut and how long the seat took to stop are in
`metrics.json` and `report.md`.

The author model is a command: the prompt goes to its stdin, the first `{…}` that parses on its stdout
is the answer. `--author-cmd "<command>"`, default `claude -p --model sonnet`. Each call is timed
(`author-calls.jsonl` has the prompts and replies); the meeting's own times count from the moment a
request was posted, never from the model's thinking. `--author-timeout-s` (180) limits one call.

```sh
node run.mjs --base … --scenario scenarios/walk-persona.json --out … --author persona --author-cmd "node fake-author.mjs"
```

### What comes out (`--out`)

| File | Content |
|---|---|
| `report.md` | 總覽 (the totals), 會前閱讀 (each stage's seconds, counts, the result lines), 每一輪, 每一段發言, 點名, 座位與背後靈, 查詢, 問搜尋人員, 打斷, 作者模型, 錯誤, 警告. |
| `metrics.json` | The same numbers for programs; times are ms since the run started. |
| `transcript.md` | The conversation in order with `+mm:ss`, raised-hand lines, search answers with their pages, then the scribe's minutes. |
| `events.jsonl` | Every envelope with its receive time (`recv_ms` epoch, `t_ms` since the start); stream notes (open, reconnecting, gap, reload) as `{"stream": …}` lines. |
| `minutes.md`, `view.json`, `job.json` | The server's `minutes.md`, the final `MeetingView`, the last job object. |
| `requests.jsonl` | Every HTTP call: method, path, body, status, ms. |
| `author-calls.jsonl` | Persona mode: each call of the author model. |

What the numbers mean: *time to first word* = `say` posted until the first `delta` of the first speaker;
*hands back* = the first `turn` event after the say (the server sends the raised hands once, when every
asked seat has answered); a speech's length is counted in characters and sentences (split on 。！？!? and
newlines; a seat says 2 to 5 by default, 1 to 2 when asked for the point, up to 10 when asked for detail; the report flags speeches outside 1 to 6); a seat's 背後靈 time = from the end of its speech to the next
status event whose `updated` changed.

### Known gaps in what the API shows

- The first speaker's own raised line is in no event (`hand` lists only the hands that wait), so it is
  reported as "spoke first" without a line. A seat that passed is one that is neither the first speaker
  nor in a `hand` event.
- `MeetingView` and the events carry no list of queries. `report.md` shows when a seat was `asking`;
  the questions and their states need `--data` (reads `queries.jsonl` of the meeting folder).
- `updated` of a seat's status has one-second resolution, so a change in the same second as the earlier
  one is not seen; the report then also shows the time to the next status event.

## The flaky proxy

For the server under test, so its cloud calls, web search and downloads meet a bad network:

```sh
node flaky-proxy.mjs --port 18080 --delay-ms 200-3000 --drop 0.15 --stall 0.1 --stall-ms 5000-20000 --seed 7
HTTPS_PROXY=http://127.0.0.1:18080 HTTP_PROXY=http://127.0.0.1:18080 LORECOUNCIL_DATA=… cargo run -p lc-server
```

- `--delay-ms A-B`: a random wait before each new connection is made.
- `--drop X`: this share of new connections is closed right after it was made (a tunnel gets its
  `200` and is closed).
- `--stall X --stall-ms A-B`: this share of connections stops passing bytes once, when the first answer
  byte has arrived, for that long, then goes on.
- `--stall-after-bytes N` (default 0): the stall starts once N answer bytes have passed. At 0 it starts
  at the first answer byte, which in a TLS tunnel is the handshake; give a few thousand (for example
  `8192`) to stall inside the response. A tunnel that carries fewer bytes is never stalled.
- `--seed N`: the same seed and the same order of connections inject the same things.
- Connections to 127.0.0.1, localhost and ::1 are passed straight through (the page and the local model
  server are not touched); `--no-local-bypass` turns that off, to test the proxy against a local server.
- One line per connection (host, what was injected); the totals when it is stopped with Ctrl-C.
- Handles `CONNECT` tunnels and plain HTTP requests with an absolute URL. It does not look into TLS.

```sh
curl -x http://127.0.0.1:18080 http://127.0.0.1:18950/   # with --no-local-bypass: delay, drop, stall are visible
```

## Offline checks

```sh
cd L-Council/scripts/e2e && node --test test/
# the walk server (scripted models, a fake paper, no network), then the driver on it:
cd L-Council && LC_WALK_PORT=18941 LC_WALK_SECONDS=900 cargo test -p lc-server joined::walk -- --ignored --nocapture
node run.mjs --base http://127.0.0.1:18941 --scenario scenarios/walk.json --out /path/to/scratch/walk
```

The walk server does not create meetings without a document yet, so `walk*.json` use `topic: "first"`;
the no-document request is checked by `--dry-run` and by the mock server in `test/`.
