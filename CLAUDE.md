# LoreForge — notes for Claude Code

Monorepo of the author's local-first apps. Each app folder is its own Cargo workspace (L-Deck is a
Swift app) with its own `CLAUDE.md`, which Claude Code loads when working there; L-Deck has none, see its `README.md`.

- `commons/` shared crates and web components; apps depend on `../commons/crates/<name>`.
- `L-Paper/`, `L-Brain/`, `L-Slide/`, `L-Reader/`, `L-Echo/`, `L-Shelf/`, `L-Deck/` apps (formerly PaperComposer,
  KnowledgeBase, SlideComposer, LoreReader, LoreEcho, LoreShelf, NeonDeck), and `L-Chron/` (its data names use
  `LoreChron`). Folders, app bundles and window names use the
  `L-` names; identifiers that data depends on keep the old ones: `private/<App>/`, `private-example/<App>/`,
  `~/Library/Application Support/<App>/`, keychain services, env vars, crate names, bundle ids, the Rust type `KnowledgeBase`.
- `private-example/` (public): the minimal content each app needs to open, same layout as
  `private/`. Apps seed `private/<App>` from it on first run and never write into it.
- `private/` is **ignored**: each subfolder is a separate private git repo —
  `private/shared/` (profile, fonts, deny words, `docs/ecosystem-design.md` = the overall
  design; may be missing on other machines) and `private/<App>/` (one app's data).
- Find these with `lore-home` (`Home::discover`, `seed_app`, `shared_file`, `prefs`); never
  hard-code `../private`. Personal choices (fonts, field-specific lists, who the user is)
  go in `private/shared` or the app's private folder, with a neutral default in public.
- Colours: one theme for every app (`commons/ui/theme.css` + `theme.js`, chosen once, kept in
  `private/shared/ui.toml` through `lore_home::theme`). An app's stylesheet has no palette of its
  own (new CSS uses `--accent-text` for accent text, line icons and thin borders); documents (slides, PDF
  pages, the paper sheet, exports, thumbnails) never take theme colours.
  Two exceptions: L-Brain's colours for card domains (`--g1…--g12`), and L-Slide's presenter console,
  which is dark in every theme.

## Rules

- This repo is public. Never commit anything from `private/`, personal data, real user paths,
  e-mail addresses, keys, real papers/decks, employer/course names or licensed font names.
  The hooks (`sh scripts/install-hooks.sh`) block `private/`, words in
  `private/shared/deny-words.txt`, files > 5 MB and (with gitleaks) secrets — a safety net,
  not the rule.
- Keys, passwords and tokens live outside LoreForge (OS keychain; see README "Keys and models");
  local models in `LOCAL_LLM_HOME`. Code refuses to write key files inside a git work tree.
- Never write to the real `private/` repos from tests; tests use temp dirs and synthetic data.
- Commits: ellrin is the only author; no `Co-Authored-By` or AI attribution trailers.
  Claude is mentioned only in README "Development notes" / "開發說明" sections.
- Test only the affected scope: the tests of the code you changed (`cargo test -p <crate> <filter>`) plus a
  direct check of the new behaviour (e.g. a fake document in a temp dir); they pass before a commit. Run a whole
  workspace only when a shared commons crate's API or behaviour changes for other apps, or once at the end of large
  work. Never run unrelated tests (they waste the author's tokens).
- Anything in L-Paper or L-Slide that writes LaTeX (drafting, revisions, imports,
  exports, diffs) must stay compatible with `commons/crates/lore-notation` (the author's
  registry of symbols, equations, abbreviations and labels): use the registered macros,
  refer with `\ref{…}` (never a typed "Table 1"), keep `notation.tex` intact, run its
  checks on the generated text, and say in the hand-off how the change was checked.
- Large work (several modules, more than about an hour, or more than one app or crate): ask the author at planning
  time whether to run it with the method in the author's global instructions (the main model plans, freezes the
  shared parts and checks; one subagent per package (Sonnet by default) builds, all in parallel; screens are the main model's
  own work). Other long-running work (large test runs, real-file comparisons) goes to a background subagent so the
  main conversation stays free.
- Example/test users: `ellrin`, then `daidai`; never invent names that look like real people.
- Replies to the author, and the apps' interface text, in Traditional Chinese (繁體中文).

## UI

- Subtract first. Decide what the screen is for, then remove every word, control and panel the
  user does not need for that. Add an element only when the author asked for it, on that screen or
  as a shared function of every app; otherwise mention it in one line.
- Few words. Interface text tells the user what to do: short labels, icon plus verb. An
  explanation only where it is needed, and brief: one short line, never a paragraph, a subtitle,
  a list of hints or how-to steps.
- Explanation belongs to content (cards, teaching text, deck and paper text), not to the
  interface around it.
- Someone who opens the app with nothing in mind must see what to do from the layout and one
  obvious first action. One thing at a time, comfortable spacing; never many questions and much text
  at once.
- Rarely used things go inside the settings gear; an extra overlay has an on/off switch and stays
  off until asked for; top bars stay minimal.
- Nothing is skipped silently, but skipped items and warnings are listed where the user can look (a
  job's warnings), not added to the main screen. An error that stops what the user is doing says what
  to do next.
