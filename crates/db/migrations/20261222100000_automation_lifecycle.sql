-- Automation lifecycle: deactivate, reactivate and delete.
--
-- A run only starts for an active automation. The routing step reads the live
-- triggers before it inserts the run, so a deactivation or deletion committed
-- in between could otherwise start a run of an automation that is no longer
-- live. The check takes a share lock on the automation row: a deactivation or
-- deletion (which locks it for update) either waits for this run to commit and
-- then cancels or removes it, or commits first and this insert fails, so the
-- job is retried and routes the event again without that automation.
CREATE FUNCTION run_requires_active_automation() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM 1 FROM automation
      WHERE account_id = NEW.account_id AND id = NEW.automation_id AND status = 'active'
      FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'automation % is not active', NEW.automation_id
            USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER run_requires_active_automation BEFORE INSERT ON run
    FOR EACH ROW EXECUTE FUNCTION run_requires_active_automation();

-- The ledger of DMChat's sent messages: the platform message id of every
-- sent outbound message, kept even when the outbound message itself is
-- deleted with its automation. Echo matching (human-reply detection) uses
-- it, so the echo of a message whose automation was deleted meanwhile is
-- still recognised as DMChat's own. Purged after 30 days, like raw events.
CREATE TABLE sent_message (
    account_id           uuid NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    platform_message_id  text NOT NULL,
    sent_at              timestamptz NOT NULL,
    PRIMARY KEY (account_id, platform_message_id)
);
CREATE INDEX sent_message_sent_at_idx ON sent_message (sent_at);
ALTER TABLE sent_message ENABLE ROW LEVEL SECURITY;
ALTER TABLE sent_message FORCE ROW LEVEL SECURITY;
-- The retention purge is system code: it spans Accounts under an explicit,
-- transaction-local flag.
CREATE POLICY sent_message_scope ON sent_message USING (
    account_id = nullif(current_setting('app.account_id', true), '')::uuid
    OR current_setting('app.retention_purge', true) = 'on'
);

-- Written by the database whenever an outbound message is recorded as sent,
-- whatever code path records it.
CREATE FUNCTION record_sent_message() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.status = 'sent' AND NEW.platform_message_id IS NOT NULL THEN
        INSERT INTO sent_message (account_id, platform_message_id, sent_at)
        VALUES (NEW.account_id, NEW.platform_message_id, coalesce(NEW.sent_at, NEW.created_at))
        ON CONFLICT DO NOTHING;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER record_sent_message AFTER INSERT OR UPDATE OF status, platform_message_id
    ON outbound_message FOR EACH ROW EXECUTE FUNCTION record_sent_message();
