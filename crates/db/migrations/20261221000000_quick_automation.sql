-- Quick Automations, contacts, runs and the outbox (Release 0 data model).
-- Every tenant table carries account_id, has RLS keyed by app.account_id
-- (ADR-0008), and references other tenant rows through (account_id, id) so a
-- row can never point into another Account.

-- Lets tenant tables reference a channel account through (account_id, id).
ALTER TABLE channel_account ADD UNIQUE (account_id, id);

-- Template catalogue (ADR-0010): system data shared by every Account, seeded
-- from templates/<id>/v<N>.json at startup.
CREATE TABLE template (
    id          text NOT NULL,
    version     integer NOT NULL CHECK (version > 0),
    definition  jsonb NOT NULL,
    PRIMARY KEY (id, version)
);

CREATE TABLE automation (
    id                    uuid PRIMARY KEY,
    account_id            uuid NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    status                text NOT NULL DEFAULT 'draft'
                          CHECK (status IN ('draft', 'active', 'inactive')),
    template_id           text NOT NULL,
    template_version      integer NOT NULL,
    toggles               jsonb NOT NULL DEFAULT '{}'::jsonb,
    answers               jsonb NOT NULL DEFAULT '{}'::jsonb,
    -- Rendered from the template on every save (ADR-0005); NULL until the
    -- form is first saved.
    draft_flow            jsonb,
    -- The flow version new runs use; NULL until the first publish (Activate).
    live_flow_version_id  uuid,
    -- Incremented by every save; Activate must name the revision it publishes.
    revision              integer NOT NULL DEFAULT 0,
    created_at            timestamptz NOT NULL,
    updated_at            timestamptz NOT NULL,
    UNIQUE (account_id, id),
    FOREIGN KEY (template_id, template_version) REFERENCES template (id, version)
);
CREATE INDEX automation_account_idx ON automation (account_id, created_at DESC);

-- Immutable published snapshots. Never updated; never deleted while a sent
-- message may reference them (ADR-0002).
CREATE TABLE flow_version (
    id             uuid PRIMARY KEY,
    account_id     uuid NOT NULL,
    automation_id  uuid NOT NULL,
    number         integer NOT NULL CHECK (number > 0),
    flow           jsonb NOT NULL,
    -- For a Quick Automation, the form it was rendered from:
    -- {"toggles": ..., "answers": ...}.
    source         jsonb,
    created_at     timestamptz NOT NULL,
    UNIQUE (account_id, id),
    UNIQUE (account_id, automation_id, number),
    FOREIGN KEY (account_id, automation_id) REFERENCES automation (account_id, id) ON DELETE CASCADE
);

CREATE FUNCTION flow_version_is_immutable() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'flow versions are immutable';
END $$;
CREATE TRIGGER flow_version_immutable BEFORE UPDATE ON flow_version
    FOR EACH ROW EXECUTE FUNCTION flow_version_is_immutable();

ALTER TABLE automation
    ADD FOREIGN KEY (account_id, live_flow_version_id) REFERENCES flow_version (account_id, id);

-- Live triggers: written when an automation is published. The draft's trigger
-- settings live in automation.answers until then.
CREATE TABLE trigger (
    id                uuid PRIMARY KEY,
    account_id        uuid NOT NULL,
    automation_id     uuid NOT NULL,
    -- The published version this trigger belongs to: a run started by it
    -- follows exactly this version, even if a publish happens meanwhile.
    flow_version_id   uuid NOT NULL,
    kind              text NOT NULL CHECK (kind IN ('comment')),
    post_scope        text NOT NULL CHECK (post_scope IN ('specific', 'any')),
    media_id          text,
    keywords          text[] NOT NULL,
    exclude_keywords  text[] NOT NULL DEFAULT '{}',
    include_replies   boolean NOT NULL DEFAULT false,
    created_at        timestamptz NOT NULL,
    CHECK ((post_scope = 'specific') = (media_id IS NOT NULL)),
    FOREIGN KEY (account_id, automation_id) REFERENCES automation (account_id, id) ON DELETE CASCADE,
    FOREIGN KEY (account_id, flow_version_id) REFERENCES flow_version (account_id, id) ON DELETE CASCADE
);
CREATE INDEX trigger_automation_idx ON trigger (account_id, automation_id);

CREATE TABLE contact (
    id               uuid PRIMARY KEY,
    account_id       uuid NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    last_inbound_at  timestamptz,
    paused_until     timestamptz,
    created_at       timestamptz NOT NULL,
    UNIQUE (account_id, id)
);

-- A contact's id on a channel account (for Instagram, the IGSID: the same in
-- comment and messaging webhooks).
CREATE TABLE contact_identity (
    id                  uuid PRIMARY KEY,
    account_id          uuid NOT NULL,
    contact_id          uuid NOT NULL,
    channel_account_id  uuid NOT NULL,
    external_id         text NOT NULL,
    username            text,
    created_at          timestamptz NOT NULL,
    UNIQUE (account_id, channel_account_id, external_id),
    FOREIGN KEY (account_id, contact_id) REFERENCES contact (account_id, id) ON DELETE CASCADE,
    FOREIGN KEY (account_id, channel_account_id)
        REFERENCES channel_account (account_id, id) ON DELETE CASCADE
);

CREATE TABLE run (
    id                  uuid PRIMARY KEY,
    account_id          uuid NOT NULL,
    automation_id       uuid NOT NULL,
    flow_version_id     uuid NOT NULL,
    contact_id          uuid NOT NULL,
    status              text NOT NULL CHECK (status IN (
                            'running', 'waiting_question', 'waiting_delay',
                            'completed', 'cancelled', 'failed')),
    current_node_id     uuid,
    -- Incremented whenever the run advances or is cancelled; timers carry the
    -- value they were scheduled with (ADR-0004).
    wait_seq            integer NOT NULL DEFAULT 0,
    origin_comment_id   text,
    private_reply_used  boolean NOT NULL DEFAULT false,
    cancel_reason       text,
    error               text,
    created_at          timestamptz NOT NULL,
    updated_at          timestamptz NOT NULL,
    ended_at            timestamptz,
    UNIQUE (account_id, id),
    FOREIGN KEY (account_id, automation_id) REFERENCES automation (account_id, id) ON DELETE CASCADE,
    FOREIGN KEY (account_id, flow_version_id) REFERENCES flow_version (account_id, id),
    FOREIGN KEY (account_id, contact_id) REFERENCES contact (account_id, id) ON DELETE CASCADE
);
-- At most one active run per contact (ADR-0003).
CREATE UNIQUE INDEX run_one_active_per_contact ON run (account_id, contact_id)
    WHERE status IN ('running', 'waiting_question', 'waiting_delay');
CREATE INDEX run_automation_idx ON run (account_id, automation_id, created_at DESC);

-- The run log behind Activity.
CREATE TABLE step_execution (
    id          bigserial PRIMARY KEY,
    account_id  uuid NOT NULL,
    run_id      uuid NOT NULL,
    node_id     uuid NOT NULL,
    node_type   text NOT NULL,
    created_at  timestamptz NOT NULL,
    FOREIGN KEY (account_id, run_id) REFERENCES run (account_id, id) ON DELETE CASCADE
);
CREATE INDEX step_execution_run_idx ON step_execution (account_id, run_id, id);

-- Inbound comments, deduplicated on the platform comment id (ADR-0009).
CREATE TABLE comment_event (
    id                  uuid PRIMARY KEY,
    account_id          uuid NOT NULL,
    channel_account_id  uuid NOT NULL,
    contact_id          uuid NOT NULL,
    comment_id          text NOT NULL,
    media_id            text NOT NULL,
    parent_id           text,
    text                text NOT NULL,
    status              text NOT NULL DEFAULT 'pending'
                        CHECK (status IN ('pending', 'started_run', 'recorded')),
    run_id              uuid,
    received_at         timestamptz NOT NULL,
    UNIQUE (account_id, id),
    UNIQUE (account_id, comment_id),
    FOREIGN KEY (account_id, contact_id) REFERENCES contact (account_id, id) ON DELETE CASCADE,
    FOREIGN KEY (account_id, channel_account_id)
        REFERENCES channel_account (account_id, id) ON DELETE CASCADE,
    FOREIGN KEY (account_id, run_id) REFERENCES run (account_id, id) ON DELETE SET NULL (run_id)
);

-- The outbox (ADR-0009): written with the run state, delivered by send jobs.
CREATE TABLE outbound_message (
    id                   uuid PRIMARY KEY,
    account_id           uuid NOT NULL,
    channel_account_id   uuid NOT NULL,
    contact_id           uuid NOT NULL,
    run_id               uuid,
    node_id              uuid,
    kind                 text NOT NULL
                         CHECK (kind IN ('private_reply', 'message', 'public_reply', 'like')),
    -- Unique per Account: the same logical send is never enqueued twice.
    idempotency_key      text NOT NULL,
    -- Private replies and comment actions address a comment.
    comment_id           text,
    -- Channel-neutral content (dmchat_content::Message) for messages.
    content              jsonb,
    status               text NOT NULL DEFAULT 'pending'
                         CHECK (status IN ('pending', 'sent', 'failed')),
    error_code           bigint,
    error_subcode        bigint,
    error_reason         text,
    platform_message_id  text,
    created_at           timestamptz NOT NULL,
    sent_at              timestamptz,
    UNIQUE (account_id, id),
    UNIQUE (account_id, idempotency_key),
    CHECK (kind <> 'private_reply' OR comment_id IS NOT NULL),
    FOREIGN KEY (account_id, contact_id) REFERENCES contact (account_id, id) ON DELETE CASCADE,
    FOREIGN KEY (account_id, channel_account_id)
        REFERENCES channel_account (account_id, id) ON DELETE CASCADE,
    FOREIGN KEY (account_id, run_id) REFERENCES run (account_id, id) ON DELETE SET NULL (run_id)
);
CREATE INDEX outbound_message_run_idx ON outbound_message (account_id, run_id);

DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['automation', 'flow_version', 'trigger', 'contact',
                             'contact_identity', 'run', 'step_execution',
                             'comment_event', 'outbound_message']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY %I ON %I USING (account_id = nullif(current_setting(''app.account_id'', true), '''')::uuid)',
            t || '_scope', t);
    END LOOP;
END $$;
