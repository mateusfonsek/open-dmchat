-- Include queued sends from before the upgrade in contact order.
DO $$
DECLARE tenant_id uuid;
BEGIN
    SET LOCAL app.identity_system = 'on';
    FOR tenant_id IN SELECT id FROM account LOOP
        PERFORM set_config('app.account_id', tenant_id::text, true);
        UPDATE job j SET partition_key = 'send:' || m.channel_account_id || ':' || m.contact_id
        FROM outbound_message m
        WHERE j.account_id = tenant_id AND m.account_id = j.account_id
          AND j.kind = 'send_outbound' AND j.status IN ('pending', 'running')
          AND j.payload->>'outbound_message_id' = m.id::text;
    END LOOP;
END $$;
