# The first message of a comment-started run is sent as a private reply automatically

Status: accepted (2026-12-15)

Flow authors do not choose a "send mode". The first message of a run started by
a comment is sent as a private reply to that comment; every later message needs
an open messaging window. If the run was not started by a comment, or that
comment's private reply was already used (Meta allows one per comment), the
message follows the window rule. We chose this over an explicit per-message send
mode because the only valid choice is always determined by the run's state, so
exposing it would only let authors build flows that fail at send time.
