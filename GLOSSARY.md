# DMChat

DMChat automates Instagram direct-message conversations for professional accounts:
comments, messages and button taps start automations that reply on the owner's behalf.

## Tenancy and identity

**Account**:
The tenant: an isolated space holding the automations, contacts and settings of exactly one Instagram account.
_Avoid_: workspace, page, tenant (in product text), user

**Instagram account**:
An Instagram professional account (business or creator) connected to an Account. The generic, channel-neutral term is **Channel account**.
_Avoid_: profile, page

**Business connection**:
A Meta business portfolio's grant of access to one or more Instagram accounts, obtained when someone signs in.
_Avoid_: login, token, integration

**Access key**:
The secret of one installation, which DMChat asks for before anything else. It opens the installation and identifies nobody; signing in still decides which Accounts are reached.
_Avoid_: password, login, API key

**Disconnected Account**:
An Account whose Instagram account is no longer reachable (unshared at sign-in, or its Business connection broke). Its automations stop; its data is kept until someone signs in again.

**Contact**:
A person who interacts with an Instagram account through comments, messages or taps.
_Avoid_: user, subscriber, lead, follower

## Automations

**Automation**:
A flow plus the triggers that start it.
_Avoid_: bot, campaign

**Trigger**:
A rule that starts a run of an automation when a matching event happens (e.g. a comment containing a keyword on a post).

**Keyword**:
A word a trigger looks for in a comment or message. It matches a whole word, ignoring case and accents. **Exclude keywords** stop a trigger even when a keyword matches.

**Root comment**:
A comment made directly on a post, as opposed to a reply inside another comment's thread. Comment triggers react only to root comments unless told otherwise.

**Activity**:
The list of an automation's runs, with each run's contact, outcome and steps; the owner's view of what an automation did.
_Avoid_: logs, history

**Flow**:
The graph of steps an automation executes.

**Flow version**:
An immutable, published snapshot of a flow. Every run follows exactly one flow version.

**Draft**:
The editable, unpublished state of a flow. Saving changes only ever updates the draft.

**Publish**:
Freezing the draft into a new flow version and making it the one new runs use. The interface always says Publish; the API calls a Quick Automation’s publish **Activate**.

**Run**:
One execution of a flow version for one contact.
_Avoid_: session, conversation, execution

**Superseded**:
The reason a run is cancelled when a newer run starts for the same contact.

**Default reply**:
The automation that answers a contact's message when nothing else matched, at most once per cooldown period.

**Paused contact**:
A contact for whom automations are switched off, typically while a human is replying; their events are only recorded.
_Avoid_: muted, blocked

**Resume**:
Ending a contact's pause early, by the owner's choice. It does not replay held events.

**Held event**:
A comment or tap that would have continued or started a run but was held back, e.g. because the contact is paused or had too many runs in the last hour. It is listed for 30 days, or for as long as its contact stays paused.
_Avoid_: blocked event, skipped event

**Clear**:
Taking held events off the list, by the owner's choice. It erases the comments' text and never touches paused contacts.

**Human reply**:
A message the account owner sends to a contact directly from Instagram, outside DMChat. It pauses the contact.
_Avoid_: manual message, agent reply

**Question**:
A part of a message that asks the contact for an answer and makes the run wait for it.

**Button**:
A tappable choice inside a message. A tap continues the flow from the button's target; it never holds a run waiting.

**Tap**:
A contact pressing a button or a quick reply.
_Avoid_: click (reserved for links)

## Quick Automations

**Template**:
A versioned, ready-made flow with options, from which Quick Automations are created.

**Quick Automation**:
An automation whose flow is produced from a template and the owner's answers to its form, instead of being edited by hand.
_Avoid_: wizard automation, easy builder

**Toggle**:
An on/off option of a template that includes or removes a part of the flow (e.g. "ask to follow").

**Answer**:
A value the owner gives to a template field (e.g. the post, the keyword, the link).

**Detach**:
Turning a Quick Automation into a hand-edited automation. It cannot be undone.

## Instagram interactions

**Private reply**:
A direct message sent in response to a comment, allowed once per comment.

**Public reply**:
A comment posted in reply to a contact's comment.

**Messaging window**:
The period after a contact's last action during which the account may send them messages.

**Follow status**:
Whether a contact follows the Instagram account: yes, no, or unknown (Instagram only reveals it after the contact has interacted with the account).

**Follow gate**:
A part of a flow that only lets the contact continue once they follow the Instagram account.
