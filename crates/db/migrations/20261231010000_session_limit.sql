-- A sign-in ends some time after it was made, even if it is used every day.
-- Sessions that already exist start counting now.
ALTER TABLE session ADD COLUMN created_at timestamptz NOT NULL DEFAULT now();
ALTER TABLE session ALTER COLUMN created_at DROP DEFAULT;
