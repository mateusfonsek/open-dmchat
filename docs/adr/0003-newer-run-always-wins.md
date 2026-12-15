# At most one active run per contact; the newer run always wins

Status: accepted (2026-12-15)

A contact has at most one active run per Instagram account. When a new run
starts (from a trigger or a tap), any other active run of that contact is
cancelled with the reason `superseded`. **There is no exception for comment
triggers**: we considered letting a comment-started run coexist with a run
waiting for an answer in the DM thread until it sent its first DM, but the
private reply lands in that same DM thread, so the contact sees the new prompt
anyway, and coexisting runs break the one-active-run invariant that the routing
and the engine rely on.
