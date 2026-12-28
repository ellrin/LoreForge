# LoreForge — notes for Claude Code

Monorepo of the author's local-first apps. Each app folder is its own Cargo workspace with its own
`CLAUDE.md` (L-Deck is a Swift app: see its `README.md`).

- `commons/`: shared crates and web components; apps depend on `../commons/crates/<name>`.
- Folders, app bundles and window names use the `L-` names; identifiers that data depends on keep the
  old ones (PaperComposer, KnowledgeBase, SlideComposer, LoreReader, LoreEcho, LoreShelf, NeonDeck,
  LoreChron, LoreCouncil) in `private/<App>/`, `~/Library/Application Support/<App>/`, keychain services, env vars,
  crates, bundle ids, the type `KnowledgeBase`.
- `private-example/` (public): the minimal content each app needs to open, same layout as `private/`.
  Apps seed `private/<App>` from it on first run and never write into it.
- `private/` is ignored: separate private git repos, `private/shared/` (profile, fonts, deny words, the
  overall design `docs/ecosystem-design.md`; may be missing on other machines) and `private/<App>/`.
  Find them with `lore-home`; never hard-code `../private`. Personal choices (fonts, field-specific
  lists, who the user is) go there, with a neutral public default.
- Colours: one theme for every app (`commons/ui/theme.css` + `theme.js`, kept in `private/shared/ui.toml`).
  An app's stylesheet has no palette of its own (new CSS uses `--accent-text` for accent text, line icons
  and thin borders); documents (slides, PDF pages, the paper sheet, exports, thumbnails) never take theme
  colours. Exceptions: L-Brain's card domains (`--g1…--g12`), L-Slide's presenter console (dark).

## Rules

- This repo is public. Never commit anything from `private/`, personal data, real user paths, e-mail
  addresses, keys, real papers/decks, employer/course names or licensed font names. The hooks
  (`sh scripts/install-hooks.sh`) are a safety net, not the rule.
- Keys, passwords and tokens live outside LoreForge (the OS keychain); local
  models in `LOCAL_LLM_HOME`. Code refuses to write key files inside a git work tree.
- Never write to the real `private/` repos from tests; tests use temp dirs and synthetic data.
- Commits: ellrin is the only author; no `Co-Authored-By` or AI attribution trailers. Claude is mentioned
  only in README "Development notes" / "開發說明" sections.
- A rule the author asked for (a function, a schema field, a line of a prompt) carries its reason where it is
  defined: one line in English, the length of a commit subject, saying what goes wrong without it. Before removing or
  rewriting such code, read that line and `git log -S`; carry the rule over, or tell the author it goes.
- Test only the affected scope: `cargo test -p <crate> <filter>` for the code you changed, plus a direct
  check of the new behaviour; they pass before a commit. A whole workspace only when a shared commons
  crate changes for other apps, or once at the end of large work. Never run unrelated tests.
- Anything in L-Paper or L-Slide that writes LaTeX (drafting, revisions, imports, exports, diffs) stays
  compatible with `commons/crates/lore-notation`: registered macros, `\ref{…}` (never a typed "Table 1"),
  `notation.tex` intact, its checks run on the generated text; the hand-off says how it was checked.
- Long-running work (large test runs, real-file comparisons) goes to a background subagent so the main
  conversation stays free.
- Example/test users: `ellrin`, then `daidai`; never invent names that look like real people.
- Replies to the author, and the apps' interface text, in Traditional Chinese (繁體中文).

## UI

- Subtract first. Decide what the screen is for, then remove every word, control and panel the user does
  not need for that. Add an element only when the author asked for it, on that screen or as a shared
  function of every app; otherwise mention it in one line.
- Few words. Interface text tells the user what to do: short labels, icon plus verb. An explanation only
  where it is needed: one short line, never a paragraph, a subtitle, a list of hints or how-to steps.
- Explanation belongs to content (cards, teaching text, deck and paper text), not to the interface.
- Someone who opens the app with nothing in mind must see what to do from the layout and one obvious first
  action. One thing at a time, comfortable spacing; never many questions and much text at once.
- Rarely used things go inside the settings gear; an extra overlay has an on/off switch and stays off until
  asked for; top bars stay minimal.
- Nothing is skipped silently: skipped items and warnings go where the user can look (a job's warnings),
  not on the main screen. An error that stops the user says what to do next.
