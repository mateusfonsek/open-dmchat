# Install DMChat

[Português](install.pt-BR.md)

From nothing to a comment answered by direct message, in order. Follow the steps
one by one: each depends on the ones before it. The Meta app (step 4) takes the
longest.

1. [Before you start](#1-before-you-start)
2. [Prepare the Instagram account](#2-prepare-the-instagram-account)
3. [Prepare the server](#3-prepare-the-server)
4. [Create the Meta app](#4-create-the-meta-app)
5. [Start DMChat](#5-start-dmchat)
6. [Connect the webhook](#6-connect-the-webhook)
7. [Sign in](#7-sign-in)
8. [Create and test an automation](#8-create-and-test-an-automation)

Something went wrong? See [Common problems](#common-problems).

## 1. Before you start

You need:

- **A server** that stays on, with a public IP address. 1 GB of memory is enough
  to start. Allow inbound TCP ports 80 and 443, plus 22 if you use SSH.
- **An address** for DMChat, such as `app.example.com`. A subdomain of a domain
  you already own works.
- **An Instagram account** you can turn into a professional one.
- **A Facebook profile**, your own. It administers the Meta app and never appears
  to the people who comment. Do not create a second profile for the project:
  Meta allows one per person and may block the other.

In your domain's DNS, create an **A** record from the address to the server's IP.
If your DNS service offers to proxy the traffic, turn that off, so that DMChat can
get its own HTTPS certificate. Check it from your computer:

```sh
dig +short app.example.com
```

It must print the server's IP.

## 2. Prepare the Instagram account

Do this in the Instagram app on your phone, for each account DMChat will answer
for.

1. In **Settings and activity → Account type and tools**, switch to a
   professional account, business or creator. A Facebook Page is not needed.
2. In **Account privacy**, make sure the account is public.
3. Allow DMChat to send messages: **Settings and activity → Messages and story
   replies → Message controls → Connected tools → Allow access to messages**.
   Turn it on.

> [!IMPORTANT]
> Do not skip item 3. While it is off, DMChat still likes and answers comments,
> but Instagram refuses every direct message. The menu names change between
> versions: **Message controls** can also be called **Message requests**. The
> setting may be off on an account that has just become professional.

## 3. Prepare the server

Connect to the server and install Docker, if it is not there yet. Docker has
[instructions for each system](https://docs.docker.com/engine/install/). On most
Linux servers, as root:

```sh
curl -fsSL https://get.docker.com | sh
docker compose version
```

The version must be v2.23.1 or newer.

Now download DMChat's two files. `compose.yml` says what to run, and `.env` holds
your settings. The images are ready-made, for amd64 and arm64.

```sh
umask 077
mkdir -p /opt/dmchat && cd /opt/dmchat
base=https://raw.githubusercontent.com/mateusfonsek/open-dmchat/v0.3.0
curl -fsSLo compose.yml "$base/compose.self-host.yml"
curl -fsSLo .env "$base/.env.self-host.example"
```

Generate the six random values. This fills in only the ones still blank:

```sh
for name in ACCESS_KEY WEBHOOK_VERIFY_TOKEN TOKEN_ENCRYPTION_KEY \
    POSTGRES_PASSWORD MIGRATOR_DB_PASSWORD APP_DB_PASSWORD; do
  sed -i.bak "s/^$name=\$/$name=$(openssl rand -hex 32)/" .env
done
rm .env.bak
```

Open the file with `nano .env` and set `PUBLIC_URL` to your address, such as
`https://app.example.com`, without a trailing slash. Save with Ctrl+O and Enter,
and leave with Ctrl+X. Then see what is still missing:

```sh
grep -E '=$' .env
```

It must list exactly these three, which come from Meta in the next step:

```text
META_APP_ID=
META_APP_SECRET=
META_LOGIN_CONFIG_ID=
```

One of the values is the **access key**. DMChat asks for it before anything else,
so that nobody else can use your server. Show it, and save it in your password
manager:

```sh
grep ^ACCESS_KEY= .env
```

`.env` holds passwords. Never publish it or paste it into a chat.

## 4. Create the Meta app

Each installation has its own Meta app. Stay signed in to your Facebook profile
in one browser for the whole step.

### 4.1 Register as a developer

Skip this if you already have access to the App Dashboard.

1. Open [developers.facebook.com](https://developers.facebook.com) and choose
   **Get Started**.
2. Accept the terms, confirm your phone number and email with the codes Meta
   sends, and choose an occupation.

### 4.2 Create a business portfolio

The app has to belong to a business portfolio, and so does the Instagram account.

1. Open [business.facebook.com](https://business.facebook.com), open the portfolio
   selector and create a portfolio. Confirm the email Meta sends. If you already
   have one for this project, use it. Never use a client's or an employer's: the
   app would belong to them.
2. In the portfolio's settings, open **Accounts → Instagram accounts → Add** and
   sign in with the Instagram account from step 2. If another Instagram account is
   open in this browser, sign out of it first, or you may add the wrong one.

You do not need to verify the business.

### 4.3 Create the app

1. Open [the app creation page](https://developers.facebook.com/apps/creation/).
   Enter a name and a contact email.
2. As the use case, choose only **Manage messaging & content on Instagram**. A use
   case cannot be removed later.
3. As the business portfolio, choose the one from 4.2.
4. Finish creating the app. Leave it unpublished.

### 4.4 Add the permissions

1. Open **Use cases → Manage messaging & content on Instagram → Customize**.
2. Open **API setup with Unified login**. If you land on the setup with Facebook
   login, leave it: Meta calls it obsolete, and DMChat does not use it.
3. In **Permissions and features**, add these four. The ones marked **Ready for
   testing** are already added.

   - `instagram_basic`
   - `instagram_manage_messages`
   - `instagram_manage_comments`
   - `instagram_manage_engagement`

`public_profile` is always there and cannot be removed. That is fine.

### 4.5 Register the return address

Back in **API setup with Unified login**, register this redirect URL and save.
Use your own address, with no slash at the end:

```text
https://app.example.com/api/auth/callback
```

### 4.6 Create the login configuration

Do not use the **Create new configuration** button of the Unified login page: it
asks for advertising permissions and leaves out `instagram_manage_engagement`.
Create the configuration by hand instead.

In the side menu, under **Facebook Login for Business**, there are two similar
items. **Settings** has the OAuth switches. **Configurations** has the button to
create a configuration: open that one, and choose:

| Screen | Choice |
|---|---|
| Name | `DMChat` |
| Login variation | **General** |
| Products | none |
| Access token | **System-user access token** |
| Token expiration | **Never** |
| Assets | only **Instagram accounts** |
| Permissions | only the four from 4.4 |

The token type and its expiration cannot be changed later. With an expiring token,
DMChat stops answering when it expires.

Copy the **configuration ID** at the end.

### 4.7 Invite the Instagram account as a tester

1. Open **App roles → Roles → Add people** and choose **Instagram Tester**, which
   is not the same as Tester. Enter the Instagram username.
2. In a browser, signed in to Instagram as that account, open **Settings →
   Website permissions → Apps and websites → Tester invites** and accept.

Until the invite is accepted, that account cannot be connected.

### 4.8 Copy the values to the server

The app ID and the app secret are in **App settings → Basic**. On the server, open
`nano /opt/dmchat/.env` and fill in:

| Setting | Value |
|---|---|
| `META_APP_ID` | the app ID |
| `META_APP_SECRET` | the app secret |
| `META_LOGIN_CONFIG_ID` | the configuration ID from 4.6 |

Then run `grep -E '=$' .env` in that folder again. It must print nothing.

## 5. Start DMChat

```sh
cd /opt/dmchat
docker compose up -d --wait
docker compose ps
```

The first start downloads the images. `api`, `worker`, `postgres` and `proxy` must
be running. `migrate` prepares the database and exits, so it is not listed.

Now check the address, with yours in place of the example:

```sh
curl -fsS https://app.example.com/healthz
```

It must answer `ok`. The HTTPS certificate is issued on the first start and can
take a minute. If it still fails after that, see
[The address does not open](#the-address-does-not-open).

Keep a copy of `.env` in a password manager. Without `TOKEN_ENCRYPTION_KEY`, every
Instagram account has to sign in again.

## 6. Connect the webhook

This is how Instagram tells DMChat about a comment. DMChat must be running,
because Meta checks the address as you save.

1. On the server, show the verify token:

   ```sh
   grep WEBHOOK_VERIFY_TOKEN /opt/dmchat/.env
   ```

2. In the Meta app, open **API setup with Unified login → Configure webhooks** and
   enter:

   | Field | Value |
   |---|---|
   | Callback URL | `https://app.example.com/webhooks/instagram`, with your address |
   | Verify token | what comes after the `=` |

3. Verify and save, then subscribe to these five fields:

   - `comments`
   - `messages`
   - `messaging_postbacks`
   - `messaging_referral`
   - `messaging_seen`

Skip **Generate access tokens** and **Complete App Review**. DMChat gets its own
token when you sign in.

## 7. Sign in

1. Open your address and enter the access key: what comes after `ACCESS_KEY=` in
   `.env`. The browser remembers it for 30 days.
2. Choose **Continue with Meta**, then the business portfolio from 4.2.
3. **Check which Instagram account is selected.** Meta may preselect another one
   of yours. Leave only the accounts DMChat should answer for.
4. If Meta shows **Allow access to messages**, turn it on.
5. Accept the permissions.

You land on the list of automations, with your account in the account switcher.

To add another Instagram account later, repeat step 2, the second item of 4.2, and
4.7 for it, then sign in again **with all the accounts selected**. Accounts you
leave out are disconnected.

## 8. Create and test an automation

1. Choose **New automation**. Pick a post, or **Any post**, and type a keyword.
2. Write the messages and add your link.
3. Choose **Publish**. A saved draft does not answer anyone.
4. From **another** Instagram account, comment the keyword on the post. DMChat
   ignores comments from the account itself.

Within seconds the comment gets its reply, and the direct message arrives. If the
contact does not follow you, it goes to their **message requests**. If you sent a
welcome message, tap its button and check that the link comes.

Ask someone who has no role in the Meta app to try it too. People who comment do
not need to be testers.

Every step appears in **Activity**, with the reason when a message was not sent.

That is it: DMChat is running. To update it, back it up or change a setting, see
[Self-hosting](self-hosting.md).

## Common problems

### The comment is answered, but the direct message fails

**Activity** says “Instagram didn’t allow this message (Instagram error 200)”.

**Allow access to messages** is off in the Instagram account that answers. Turn it
on as in [step 2](#2-prepare-the-instagram-account), in each account. There is no
need to sign in again. Then post a **new** comment: DMChat does not resend a
message that failed.

If it is already on, open the login configuration (4.6) and check that
`instagram_manage_messages` is listed. If you have to add it, sign in to DMChat
again.

### Nothing happens after a comment

- **Activity** is empty: check that the five webhook fields are subscribed (step
  6), that the account is public, and that the automation is published.
- The automation is for a specific post, and the comment is on another one.
- The keyword is part of a longer word. Only whole words match.
- The comment is a reply to another comment. Turn on **Include replies in comment
  threads** if you want those.

### The address does not open

Look at what the proxy says:

```sh
cd /opt/dmchat
docker compose logs proxy --tail=50
```

- Check that `dig +short app.example.com` prints the server's IP, and that ports
  80 and 443 are open.
- If the log shows that a certificate could not be obtained and the address is
  right, restart the proxy **once** with `docker compose restart proxy` and wait a
  minute. Do not repeat it many times: certificate authorities limit how many
  certificates an address can get in a week.

### Meta does not show “API setup with Unified login”

The app does not belong to a business portfolio. Connect it to the one from 4.2.

### The Instagram account is not offered when signing in

- It is not in the portfolio you chose. Add it as in 4.2.
- It is a personal account. Switch it to professional.
- The tester invite was not accepted (4.7).

### Sign-in fails

- **URL blocked:** the redirect URL in 4.5 is not exactly your address followed by
  `/api/auth/callback`.
- The configuration ID in `.env` is not the one from 4.6. After editing `.env`,
  run `docker compose up -d --wait` again.

### The webhook cannot be verified

- DMChat is not running, or `/healthz` does not answer `ok`.
- The verify token was pasted with a space, or it is not the one in `.env`.

Still stuck? [Open an issue](https://github.com/mateusfonsek/open-dmchat/issues)
with the step and the message you see. Remove passwords, tokens and personal data
first.
