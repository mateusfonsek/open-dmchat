# Inbound routing order

Status: accepted (2026-12-15)

Each inbound event for a contact is resolved by the first rule that matches:

1. **Tap** → continue from the button's target (ADR-0002).
2. **Pending question** → the message is the answer. Exception: a text that
   **exactly** equals the keyword of a live DM-keyword trigger starts that
   trigger instead.
3. **Trigger** → start a new run (ADR-0003). When several triggers match, only
   **the most specific one** fires (specific post > next post > any post); ties
   go to the most recently created automation.
4. **Default reply**, subject to its cooldown.
5. Otherwise the event is only recorded.

Always:

- a **paused** contact triggers nothing at all: no like, no public reply, no
  private reply, no run;
- echoes of our own sends never trigger anything;
- an echo that matches none of our sends is a **human reply** from the Instagram
  app: it cancels the contact's active run and pauses the contact for 24 hours
  (configurable per Account);
- comments made by the Instagram account itself are ignored;
- loop guards cap steps per run and runs per contact per hour.

The policy is a pure function `route(event, contact_state, live_triggers) → decision`.
