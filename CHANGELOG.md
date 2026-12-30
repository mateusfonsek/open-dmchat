# Changelog

## Unreleased

- New interface: sidebar and phone navigation, addresses for every screen, a
  list that describes each automation, a five-step editor with a live preview
  of the conversation, and each run as a timeline (#43).
- Held events open on the contacts paused now, leave the list after 30 days and
  can be cleared, which also erases the comments’ text (#45). **The first hourly
  cleanup after upgrading applies to events that are already older than that.**
- A session is renewed while DMChat is used, and ends after 30 days without use
  instead of 30 days after signing in.
- An automation accepts up to 100 keywords and 100 exclude keywords (#39). The
  ones already published over that keep running.
- Automations can be named (#41). The migration adds one nullable column.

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
