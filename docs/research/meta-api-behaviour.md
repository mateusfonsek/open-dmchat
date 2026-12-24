# Meta API behaviour, as measured

Results of real calls to the Graph API (v27.0, `graph.facebook.com`) with an
unpublished app, Standard Access and a tester Instagram account. ADR-0007 relies
on them. Every id, name and text below is a placeholder. Measured on 2026-12-15
unless marked **(12-23)**.

## Sign-in and tokens

| Question | Result |
|---|---|
| Token type | `debug_token`: `SYSTEM_USER`, `expires_at: 0`, only the scopes of the login configuration |
| Grant discovery | `GET /me?fields=client_business_id`, then `GET /me/assigned_instagram_accounts?fields=id,username` |
| Subscription | `POST /<IG_ID>/subscribed_apps?subscribed_fields=…` returns `{"success":true}`; nothing is subscribed before it |
| Does a new token invalidate the previous one of the same business? **(12-23)** | **No.** After the app secret was reset and a second token was generated in the dashboard, both tokens still worked |
| Unparseable token **(12-23)** | HTTP 401, `OAuthException`, code 190, no subcode |

A leaked token therefore stays usable until it is revoked explicitly: neither
resetting the app secret nor issuing a new token is enough.

A complete browser sign-in, with the `/api/auth/callback` redirect URI and the code
exchange, worked against the real API **(12-23)**. It did not invalidate the
tokens issued before it. The redirect URI must be registered exactly; otherwise
Meta stops the sign-in with "URL blocked" and never returns to DMChat.

The whole automation was then run with a second Instagram account **(12-23)**:
comment, like, public reply, private reply with a button, tap, follow request,
follow, link.

## Webhooks

`X-Hub-Signature-256` is the HMAC-SHA256 of the raw body with the app secret.
Deliveries arrive while the app is unpublished.

```jsonc
// Comment. A reply inside a thread also has "parent_id".
{"object":"instagram","entry":[{"id":"<IG_ID>","time":0,"changes":[{"field":"comments","value":{
  "id":"<COMMENT_ID>","text":"link","from":{"id":"<IGSID>","username":"contact"},
  "media":{"id":"<MEDIA_ID>","media_product_type":"FEED"}}}]}]}

// Entries below use "messaging":[…] instead of "changes".
// Button tap
{"sender":{"id":"<IGSID>"},"recipient":{"id":"<IG_ID>"},"timestamp":0,
 "postback":{"title":"Send me the link","payload":"<PAYLOAD>","mid":"<MID>"}}
// Quick-reply tap
{"sender":{"id":"<IGSID>"},"recipient":{"id":"<IG_ID>"},"timestamp":0,
 "message":{"mid":"<MID>","text":"Send me the link","quick_reply":{"payload":"<PAYLOAD>"}}}
// Echo of a button template sent by the account
{"sender":{"id":"<IG_ID>"},"recipient":{"id":"<IGSID>"},"timestamp":0,
 "message":{"mid":"<MID>","is_echo":true,"attachments":[{"type":"template",
  "payload":{"generic":{"elements":[{"title":"Hi!","buttons":[]}]}}}]}}
```

- The account's own comments and public replies arrive too: `from.id` is the
  account id, with `from.self_ig_scoped_id`.
- **The Send API and the webhooks name the same message differently (12-23).**
  Both ids are base64 with `Z` written as `ZA` and `=` as `ZD`. The send answer
  decodes to `new_ig_dm_item:1:IGMessageID:…`, the echo to
  `ig_dm_item:1:IGMessageID:…`; the rest is equal. DMChat compares that part.
- A plain-text echo has `text` instead of `attachments`. A read event also arrives.
- The same contact has one IGSID in comments, messages and conversations.

## Calls

| Call | Result |
|---|---|
| `POST /<IG_ID>/messages`, `recipient.comment_id`, button template or quick replies | `{"recipient_id":"<IGSID>","message_id":"<MID>"}` |
| Second private reply to the same comment | code -1, subcode 2534023 |
| Private reply to a comment that does not exist **(12-23)** | code 100, subcode 2534014 |
| `POST /<COMMENT_ID>/replies` | `{"id":"<REPLY_ID>"}` |
| The same on a comment that does not exist **(12-23)** | code 100, subcode 33 |
| `POST /<IG_ID>/likes` with `comment_id` | `{"success":true}`; needs `instagram_manage_engagement`, no Facebook Page |
| The same on a comment that does not exist **(12-23)** | code 100, no subcode |
| `GET /<IGSID>?fields=is_user_follow_business`, contact interacted | boolean |
| The same before the contact interacted | code 230 (consent required) → follow status unknown |
| The same for an id that does not exist **(12-23)** | code 100, subcode 33 |
| Usage headers **(12-23)** | `X-Business-Use-Case-Usage` on successful calls |

## Not measured yet

- The error after the app is removed from the business portfolio (destructive).
- A public reply to a comment that is itself a reply. DMChat replies to the parent.
- The codes for a contact who blocked the account and for a closed messaging
  window. DMChat uses the documented ones.
- Send rate limits.
