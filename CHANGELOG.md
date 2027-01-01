# Changelog

## 0.3.0 (2026-12-31)

DMChat now asks for a key before anything else.

### Upgrading from 0.2.1

**Add an access key before updating.** In the folder of your installation:

```sh
echo "ACCESS_KEY=$(openssl rand -hex 32)" >> .env
grep ^ACCESS_KEY= .env
```

Save it in a password manager: every browser asks for it after the update. Without
it, Compose refuses to update and the running version goes on. To stay open to
anyone who has the address, also set `ACCESS_KEY_REQUIRED=false`.

### New

- An [access key](docs/self-hosting.md#access-key) in front of the interface, on by
  default. Sign out also makes the browser forget it (#57).
- Pages and API answers tell browsers what they may do: a strict content security
  policy, HTTPS only, no framing. Changes asked for by another origin, even a
  neighbouring subdomain, are refused (#58).
- A demo of the interface with made-up data, online and with `VITE_DEMO=1`.
- A step-by-step [installation guide](docs/install.md), in English and Portuguese,
  written from a real installation from scratch.

### Changed

- A sign-in ends after 90 days, even if used every day. It still ends after 30 days
  without use. Existing ones start counting at the update (#59).
- Errors from Meta are logged by their codes, without their text (#59).

## 0.2.1 (2026-12-30)

Ready-made container images, for amd64 and arm64. DMChat itself is unchanged.

- An installation is now one Compose file and one settings file: nothing is
  compiled on the server (#50).
- `compose.self-host.yml` uses the published images. To keep building from a
  checkout, add `-f compose.build.yml` to the command.
- Needs Docker Compose v2.23.1 or newer.

## 0.2.0 (2026-12-30)

A new interface, and less to clean up and sign in to.

### New

- New interface: sidebar and phone navigation, addresses for every screen, a
  list that describes each automation, a five-step editor with a live preview
  of the conversation, and each run as a timeline (#43).
- Automations can be named (#41).
- Held events open on the contacts paused now, leave the list after 30 days and
  can be cleared, which also erases the comments' text (#45).

### Changed

- A session is renewed while DMChat is used, and ends after 30 days without use
  instead of 30 days after signing in (#47).
- An automation accepts up to 100 keywords and 100 exclude keywords (#39).
- Deactivating an automation asks first, because it cancels runs in progress.

### Upgrading from 0.1.0

Back up Postgres, then update as described in the
[self-hosting guide](docs/self-hosting.md). There are no new settings.

- Two migrations add nullable columns, indexes and retention policies.
- The first hourly cleanup erases the text of comments held more than 30 days
  ago, unless their contact is still paused.
- Automations already published with more than 100 keywords keep running. The
  list has to be shortened the next time the automation is saved.

### Known limits

- Only Instagram accounts added as testers of the deployment's Meta app can sign
  in, as in 0.1.0.
- What 0.1.0 lists as not verified against the real API is still not (#2).
- No Flow Builder, inbox, metrics or other triggers yet.

## 0.1.0 (2026-12-23)

First release: the comment → DM link Quick Automation, end to end, in private
mode. Verified against the real Meta API with a second Instagram account.

### Known limits

- Only Instagram accounts added as testers of the deployment's Meta app can sign
  in. Opening it to anyone needs Meta's App Review, a privacy policy and the
  data-deletion and deauthorize callbacks, which are not implemented.
- Not verified against the real API: the error after access is revoked, a public
  reply to a comment that is itself a reply, and the error codes for a contact
  who blocked the account and for a closed messaging window (#2).
- The number of keywords per automation has no limit yet (#39).
- No Flow Builder, inbox, metrics or other triggers yet.
