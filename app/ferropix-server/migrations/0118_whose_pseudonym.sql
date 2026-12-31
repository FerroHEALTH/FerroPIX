-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- Whose a pseudonym is once two persons are taken apart (#1466). It belongs to the records
-- its person held when it was made. A row then goes with its patient, so it can change its
-- person and nothing else, by pix.hand_over alone, and minted_for keeps whom it was made
-- for. One that nobody can tell the patient of stands on a person of its own without a
-- record, returned, so it is named at nobody (0087), and a steward is asked. No
-- specification governs this: our own design.

ALTER TABLE pix.pseudonym
    ADD COLUMN minted_for uuid REFERENCES pix.person (id) ON DELETE SET NULL;
CREATE INDEX pseudonym_minted_for_idx ON pix.pseudonym (minted_for)
    WHERE minted_for IS NOT NULL;

CREATE FUNCTION pix.hand_over(given uuid, receiver uuid, back boolean) RETURNS void
    LANGUAGE plpgsql
    SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    PERFORM set_config('pix.erasing', 'on', true);
    UPDATE pix.pseudonym
    SET person_id = receiver, returned = back, minted_for = coalesce(minted_for, person_id)
    WHERE value = given;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'pix.hand_over: no such pseudonym' USING ERRCODE = 'no_data_found';
    END IF;
    PERFORM set_config('pix.erasing', 'off', true);
END
$$;
REVOKE ALL ON FUNCTION pix.hand_over(uuid, uuid, boolean) FROM PUBLIC;

-- One pseudonym and the two patients it can be of, one of whom can be erased since. `aside`
-- says that it is named at nobody meanwhile; one that was a patient's current one at the
-- upgrade is not: it stays with the first until the answer.
CREATE TABLE pix.pseudonym_question (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    value uuid NOT NULL REFERENCES pix.pseudonym (value) ON DELETE CASCADE,
    first_person uuid REFERENCES pix.person (id) ON DELETE SET NULL,
    second_person uuid REFERENCES pix.person (id) ON DELETE SET NULL,
    aside boolean NOT NULL,
    state text NOT NULL DEFAULT 'open',
    asked_at timestamptz NOT NULL DEFAULT now(),
    answered_at timestamptz,
    CONSTRAINT pseudonym_question_state_check
        CHECK (state IN ('open', 'first', 'second', 'neither')),
    CONSTRAINT pseudonym_question_answered_check
        CHECK ((state = 'open') = (answered_at IS NULL))
);
CREATE UNIQUE INDEX pseudonym_question_open_key ON pix.pseudonym_question (value)
    WHERE state = 'open';

-- The records taken out before this file. A pseudonym that was made while the record was in
-- the person can be of either patient. A former one is set aside, a current one stays until
-- the steward answers, since the patient's record is read by it.
DO $$
DECLARE
    doubt record;
    holder uuid;
BEGIN
    FOR doubt IN
        WITH RECURSIVE tree (action, id) AS (
            SELECT s.id, s.person_id FROM pix.steward_action s WHERE s.kind = 'separate'
            UNION
            SELECT t.action, p.id FROM tree t JOIN pix.person p ON p.merged_into = t.id
        )
        SELECT DISTINCT ON (n.value) n.value, n.person_id <> s.person_id AS former,
               s.person_id AS first_person, l.person_id AS second_person
        FROM tree t
        JOIN pix.steward_action s ON s.id = t.action
        JOIN pix.pseudonym n ON n.person_id = t.id AND NOT n.returned AND n.minted_at < s.at
        JOIN pix.link w ON w.person_id = n.person_id AND w.record_id = s.record_id
                       AND w.valid @> n.minted_at
        JOIN pix.link l ON l.record_id = s.record_id AND upper_inf(l.valid)
        JOIN pix.person first ON first.id = s.person_id AND first.merged_into IS NULL
        WHERE l.person_id <> s.person_id
        ORDER BY n.value, s.at DESC
    LOOP
        IF doubt.former THEN
            INSERT INTO pix.person DEFAULT VALUES RETURNING id INTO holder;
            PERFORM pix.hand_over(doubt.value, holder, true);
        END IF;
        INSERT INTO pix.pseudonym_question (value, first_person, second_person, aside)
        VALUES (doubt.value, doubt.first_person, doubt.second_person, doubt.former);
    END LOOP;
END
$$;
