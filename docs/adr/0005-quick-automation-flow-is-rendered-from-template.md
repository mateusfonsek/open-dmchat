# A Quick Automation's flow is rendered from its template, not edited in place

Status: accepted (2026-12-15)

A Quick Automation stores `{template_id, template_version, toggles, answers}`.
Its flow is **derived** by `render(template, toggles, answers)` every time the
owner saves the form. Toggles are resolved at render time: steps whose
`enabledWhen` is false are removed and their incoming edges are rewired to their
`next`. The engine never sees toggles or template logic; it only runs plain
flows.

We rejected storing bindings as JSON paths into a cloned graph and skipping
disabled steps at run time: that puts template logic into the engine and lets the
graph drift from the form. Template versions are immutable, so rendering is
reproducible.

**Detaching** a Quick Automation turns its current rendered flow into a
hand-edited one. It cannot be undone.
