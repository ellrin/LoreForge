# Workspace template

The one place L-Paper reads and writes your personal material. `scripts/setup.sh`
copies it to `private/PaperComposer/`, and L-Paper uses it from there.

```
your-private-repo/
  profile/          phrase bank, vocabulary, rules, exemplars, equations
  publishers/       one folder per publisher: its .cls/.sty/.bst, a sample .tex,
                    and the template settings the app derives from them
  papers/           one folder per paper you are writing
    <paper>/
      main.tex
      sections/     one .tex per section, one sentence per line,
                    blank line between paragraphs
      refs.bib
      figures/
      .paperapp/    paragraph roles, ignored warnings, AI task log
  prompts/          your own prompt overrides (optional)
```

To keep the workspace somewhere else, choose it in the app's settings, or set
`PAPERCOMPOSER_WORKSPACE=/path/to/your-private-repo`. Your choice wins over
`private/PaperComposer/`. The choice is stored outside every repository.

Publisher files may carry their own licences. Keeping them in your private
repository avoids redistributing them.
