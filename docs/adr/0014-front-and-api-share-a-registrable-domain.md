# The front end and the API must share a registrable domain

Status: accepted (2026-12-15)

Sessions are server-side, referenced by an httpOnly, Secure, `SameSite=Lax`
cookie. Browsers do not send such a cookie on cross-site requests, so a front end
served from one domain cannot call an API on an unrelated domain. Every
deployment must therefore serve the front end and the API from the same
registrable domain (e.g. `app.example.com` and `api.example.com`, or one host
with the API under a path), with CORS allowing credentials when they are on
different subdomains. In local development the Vite dev server proxies the API.
We chose this over bearer tokens in browser storage, which would expose session
credentials to any injected script.
