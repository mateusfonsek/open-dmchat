-- Activity looks up each run's contact username by contact.
CREATE INDEX contact_identity_contact_idx
    ON contact_identity (account_id, contact_id, created_at, id);
