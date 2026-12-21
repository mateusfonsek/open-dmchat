-- A delivery stays pending until every destination has finished dispatch.
ALTER TABLE raw_event
    ADD COLUMN remaining_dispatches integer NOT NULL DEFAULT 1,
    ADD COLUMN any_routed boolean NOT NULL DEFAULT false;
