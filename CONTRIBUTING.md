# Contributing to DMChat

Thank you for helping. Issues are welcome in English or Portuguese; code,
comments, commits and pull requests are in English.

## Report a problem or suggest something

Open an [issue](https://github.com/mateusfonsek/open-dmchat/issues/new/choose).
Remove tokens, account ids, usernames and message texts from logs and
screenshots first. For a security problem, follow [`SECURITY.md`](SECURITY.md)
instead.

## Change the interface

You need only Node.js 24. The demo mode runs the whole interface with made-up
data:

```sh
cd web && npm ci && VITE_DEMO=1 npm run dev
```

Every text exists in English and Brazilian Portuguese, in `web/src/i18n.ts`. A
new language is a great first contribution: open an issue so we can plan it.

## Change the backend

[`docs/development.md`](docs/development.md) covers the setup, the tests and the
layout of the code.

## Before you write code

- For anything larger than a fix, agree on it in an issue first.
- [`GLOSSARY.md`](GLOSSARY.md) has the words the project uses. Comments
  that cite `ADR-<n>` mark design decisions already made: if your change needs
  a different one, say so in the issue.

## Before you open a pull request

- Backend: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace` pass.
- Interface: `npm run lint`, `npm run typecheck` and `npm test` pass in `web/`.
- New behaviour has a test. Every endpoint that touches an Account's data has a
  test that another Account cannot reach it.
- Test data is made up: never commit real ids, usernames or payloads.

By contributing, you agree that your work is licensed under the
[AGPL-3.0](LICENSE), like the rest of the project.
