<p align="center">
  <img src="docs/assets/hero.webp" alt="DMChat’s mascot, a speech bubble with eyes, sees the comment “guide, please!”, hops, and delivers a direct message with the link." width="100%">
</p>

<h1 align="center">DMChat</h1>

<p align="center">
  <strong>They comment. It’s sent.</strong><br>
  Someone comments your keyword on Instagram and gets your link by direct message.<br>
  Open source, lightweight, and running on your own server.
</p>

<p align="center">
  <a href="https://github.com/mateusfonsek/open-dmchat/releases"><img src="https://img.shields.io/github/v/release/mateusfonsek/open-dmchat?style=flat-square&color=18181b&label=release" alt="Latest release"></a>
  <a href="https://github.com/mateusfonsek/open-dmchat/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/mateusfonsek/open-dmchat/ci.yml?branch=main&style=flat-square&color=18181b&label=tests" alt="Test status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/mateusfonsek/open-dmchat?style=flat-square&color=18181b" alt="AGPL-3.0 license"></a>
</p>

<p align="center">
  <a href="https://mateusfonsek.github.io/open-dmchat/"><strong>Try the demo</strong></a> &nbsp;·&nbsp;
  <a href="#install">Install</a> &nbsp;·&nbsp;
  <a href="docs/install.md">Installation guide</a> &nbsp;·&nbsp;
  <a href="CHANGELOG.md">Changelog</a> &nbsp;·&nbsp;
  <a href="README.pt-BR.md">Português</a>
</p>

<br>

**The open-source ManyChat alternative that is truly yours.** Turn comments into conversations around the clock, with no monthly fee and no limit on contacts.

<img src="docs/assets/demo.webp" alt="Creating an automation: picking a post, typing the keyword, writing the message while the preview follows, and publishing." width="100%">

## Why DMChat

- **It is light.** Postgres is the only service it needs. The whole stack idles at about 55 MB of memory.
- **It installs from two files.** Ready-made images for Intel, AMD and ARM servers. Nothing to compile.
- **You see the conversation before anyone else does.** The preview follows every key you press.
- **It knows when to stay quiet.** Reply to someone yourself and DMChat steps aside for as long as you choose.
- **It tells you what happened.** Every run is a timeline, and a message that failed says why.
- **It uses Instagram’s official API.** No scraping, no browser automation, and it never sees your password.

## A look inside

<table>
  <tr>
    <td width="50%"><img src="docs/assets/feature-editor.webp" alt="The editor: a phone preview beside five numbered steps"><br><strong>Five steps, one preview.</strong> Like the comment, reply in public, welcome, ask to follow, send the link. Turn on only what you want.</td>
    <td width="50%"><img src="docs/assets/feature-run.webp" alt="A run as a timeline of steps and sent messages"><br><strong>Every run, step by step.</strong> Who commented, what was sent, and the reason when something was not.</td>
  </tr>
  <tr>
    <td><img src="docs/assets/feature-held.webp" alt="Held events, with contacts paused until a time and a button to resume them"><br><strong>You are always in charge.</strong> Contacts you answered by hand stay paused until you say otherwise.</td>
    <td><img src="docs/assets/feature-phone.webp" alt="The automation list and the editor on two phones"><br><strong>All of it on your phone.</strong> Create, publish, pause and follow up from anywhere, in English or Portuguese.</td>
  </tr>
</table>

## Install

You need a server with Docker, an address pointing at it, and a [Meta app of your own](docs/install.md#4-create-the-meta-app).

```sh
mkdir dmchat && cd dmchat
base=https://raw.githubusercontent.com/mateusfonsek/open-dmchat/v0.2.1
curl -fsSLo compose.yml "$base/compose.self-host.yml"
curl -fsSLo .env "$base/.env.self-host.example"

# fill in .env, then
docker compose up -d --wait
```

The [installation guide](docs/install.md) goes step by step, from an empty server to your first answered comment, and generates the random settings for you.

> [!IMPORTANT]
> **Read this before you start.** Instagram requires every installation to have its own Meta app, and creating it is the longest part. Until Meta reviews that app, only the Instagram accounts you add as testers can sign in. The people who comment do not need to be testers.

## How it works

<img src="docs/assets/how-it-works.en.webp" alt="Someone comments your keyword; DMChat likes and replies in public; sends a direct message with a button; asks to follow, only if they don’t yet; and delivers your link." width="100%">

The like, the public reply and the request to follow are optional. Messages wait in a queue that keeps to a steady pace per Instagram account, and a comment that Instagram reports twice is answered once.

DMChat is written in Rust and React.

## What comes next

Today DMChat covers the whole path from the comment to the link. The next ideas are story replies, keywords in direct messages, link clicks, an inbox and a visual flow builder. [Tell us which one you need](https://github.com/mateusfonsek/open-dmchat/issues): it decides what comes first.

## Contributing

Bug reports, translations and pull requests are welcome. Start with [`CONTRIBUTING.md`](CONTRIBUTING.md). Found a security problem? See [`SECURITY.md`](SECURITY.md).

If DMChat is useful to you, a star helps other people find it.

## License

[AGPL-3.0](LICENSE). You can use, change and host DMChat freely. If you offer a changed version to other people over a network, share your changes with them.

<sub>DMChat is an independent project, not affiliated with Meta or Instagram.</sub>
