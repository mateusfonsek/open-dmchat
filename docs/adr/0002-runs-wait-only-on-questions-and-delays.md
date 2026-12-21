# Runs wait only on questions and delays; buttons are entry points

Status: accepted (2026-12-15)

A run is either moving, waiting for a question's answer, or waiting for a delay.
**Buttons never hold a run**: a message with buttons continues to its `next` step,
or the run ends there. A tap always means "continue from this button's target"
in the flow version recorded in the button's payload: inside the same run if it
is still active, otherwise in a new run. We chose this over "a message with
buttons waits for a tap" because contacts tap old messages long after the run
moved on, and treating every tap as an entry point gives one rule for both cases.

A **question is a part of a message step**, not a separate step: the prompt and
the wait are one bubble. It has `onReply`, `onTimeout` and `onSkip` outputs.

## Consequences

- A published flow version is never deleted while its automation exists and any
  sent message still carries a payload pointing into it; permanently deleting
  the automation deletes its flow versions, and later taps on its old buttons
  are ignored and logged.
- A tap is routed before anything else and cancels another waiting run of the
  same contact (see ADR-0003).
- A button payload is an HMAC-signed token (instance key) holding `run_id`,
  `flow_version_id`, `node_id` and `button_id`. Payloads with an invalid
  signature are ignored and logged.
