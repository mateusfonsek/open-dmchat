# Templates are versioned JSON files in the repo, English by default

Status: accepted (2026-12-15)

Templates live in `templates/<id>/v<N>.json`, are validated in CI against the
flow schema, and are seeded into the database on deploy (upsert by
`(template_id, version)`). A published version is never changed; Quick
Automations keep pointing at the version they were created from (ADR-0005).
Before the first release, template v1 may still change in place; it is frozen
when Release 0 is tagged, and every later change is a new version. We
chose files over a database-only catalogue so templates are reviewable, testable
and open to contributions by pull request.

Default texts are i18n keys. **English is the default language**; Brazilian
Portuguese ships from the first release.

The same rule applies to the web interface: i18n from the first commit, English
by default, Brazilian Portuguese available, chosen from the browser language with
a manual switch.
