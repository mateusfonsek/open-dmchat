-- The owner's own label for an automation. NULL until they name it. It is not
-- part of the form, so it is neither published nor versioned.
ALTER TABLE automation
    ADD COLUMN name text CHECK (char_length(name) BETWEEN 1 AND 80);
