# Product

DMChat lets the owner of an Instagram professional account set up automations
that answer comments: whoever comments a keyword receives a link by direct
message. Terms are defined in `GLOSSARY.md`.

## Who uses it

Creators and small businesses, without a technical background, in English or
Brazilian Portuguese. They set up an automation around a post they are about to
publish or have just published, often from a phone, and come back to check that
it works.

## What the interface must do

- Let the owner know exactly what a contact will see **before** publishing.
- Tell automations apart at a glance: by their name, keyword and post.
- Make failures understandable: what was not sent, why, and what to do.
- Work completely on a phone and on a computer, each with its own layout.

## Principles

1. **Clarity before style.** The preview is part of the form, not decoration.
2. **One step at a time.** The editor is a numbered sequence, in the order a
   contact lives it.
3. **Publishing is not saving.** Solid green belongs to Publish alone. Amber is
   for what waits or is unpublished, red for failure and deletion, one blue for
   the current item, focus and the block being edited.
4. **State is never colour alone.** Every state has an icon and a word.
5. **Plain language.** A trigger is a sentence, not a configuration.
6. **Ask before consequences, not before everything.** Confirm what cancels
   runs, deletes data or loses edits.

## Not now

The Flow Builder, inbox, contacts and metrics have room in the navigation, but
are not shown until they exist.

Colours, type and spacing live as custom properties at the top of
`web/src/style.css`.
