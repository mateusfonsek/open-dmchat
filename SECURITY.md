# Security

## Report a vulnerability

Please do not open a public issue. Use
[private vulnerability reporting](https://github.com/mateusfonsek/open-dmchat/security/advisories/new)
on GitHub: only the maintainers see it.

Tell us the version, what an attacker could do and how to reproduce it, with
made-up data. This is a small project, so allow a few days for a first answer.
We will tell you when a fix is out and credit you, unless you prefer otherwise.

## Supported versions

Fixes go into the latest release only.

## If you host DMChat

- Keep the [access key](docs/self-hosting.md#access-key) on, generated and in a
  password manager. Without it, anyone who finds the address can use your server.
- Keep `.env` private. It holds the access key, your Meta app secret and `TOKEN_ENCRYPTION_KEY`,
  which protects the stored Instagram tokens.
- Publish only the proxy's ports, as the supplied Compose file does.
- Database backups contain contacts' usernames and message texts. Store them as
  carefully as the server.
