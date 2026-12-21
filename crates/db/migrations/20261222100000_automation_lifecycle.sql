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
