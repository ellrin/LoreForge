# One piece of research through every app

A research is an L-Chron project with one more file (`projects/<pid>/research.json`). Its id is the one id
every app uses; nothing is copied from app to app. Code: `commons/crates/lore-chron/src/research.rs`
(files), `research_http.rs` (the routes every app has, feature `http`).

| stage | app | does | its own routes |
|---|---|---|---|
| `plan` 時程 | L-Chron | an idea becomes a name, a question and dates | `POST /api/research/draft`, `…/{pid}/replan` |
| `know` 懂與不懂 | L-Brain | the concepts it needs, known or not from the cards | `…/{pid}/topics/suggest`, `…/topics/sync` |
| `literature` 文獻 | L-Reader, L-Paper | search, pick, fetch; a review paper from the picks | `…/{pid}/find`, `…/fetch`, `…/review` |
| `teach` 教材 | L-Course | a course for what is not known | `…/{pid}/course` |
| `experiment` 實驗 | L-Lab | a study, runs that go on without the app | `…/{pid}/study`, `/api/studies/{sid}/…` |
| `paper` 論文 | L-Paper | how far the sections are | `/api/research/progress` |
| `deck` 簡報 | L-Slide | a deck from the paper or from L-Lab's record | `source.kind = "lab"`, `research` on a job |
| any | L-Council | what a meeting settled | `/api/meetings/{id}/decisions`, `…/research` |

The contract of each app's part is the comment at the top of its `research.rs`; its acceptance tests are
`tests/research.rs` (L-Paper: `tests/research_api.rs`; L-Lab also `lb-ssh/tests/jobs.rs`).

- **The stages are milestones** tagged `stage:<id>`, so L-Chron shows, moves and reminds about them like
  any other. A reminder comes three days before the date.
- **Links:** `lore-<app>://research/<pid>` opens an app on its part; in the browser `/?research=<pid>`
  (`LoreLinks` in `commons/ui/shell.js`). `lore-ch://research/new?about=…` starts one from an idea.
- **An app belongs to it by a link** (`app`, `key`, `stage`, `url`), and says how far it is with
  `Research::report`: a checklist, or a share, and one line for the project's log.
- **What the author said stays.** A concept he set himself is never changed by a model or by his cards; a
  paper he turned down stays turned down.
- **L-Echo offers, he opens.** An idea is a conversation. When he asks for something to be done, one
  question (「要開 L-Reader 找文獻嗎？」) and a button; an offer he let pass is not made again.
- **Each app works alone.** Without a research nothing changes; without L-Chron's data the routes answer 404
  or an empty list, never an error page.
- `At` (`research_http`) is the only way to the files: `At::home` in the app, `At::dir` or `At::none` in
  tests.
