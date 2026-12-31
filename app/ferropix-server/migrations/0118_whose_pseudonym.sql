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
-- upgrade is not: it stays with the first until the answer. `merge_id` is the merge that gave it
-- to the patient of the answer, whose undo asks again.
CREATE TABLE pix.pseudonym_question (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    value uuid NOT NULL REFERENCES pix.pseudonym (value) ON DELETE CASCADE,
    first_person uuid REFERENCES pix.person (id) ON DELETE SET NULL,
    second_person uuid REFERENCES pix.person (id) ON DELETE SET NULL,
    aside boolean NOT NULL,
    state text NOT NULL DEFAULT 'open',
    asked_at timestamptz NOT NULL DEFAULT now(),
    answered_at timestamptz,
    merge_id uuid REFERENCES pix.merge (id) ON DELETE SET NULL,
    CONSTRAINT pseudonym_question_state_check
        CHECK (state IN ('open', 'first', 'second', 'neither')),
    CONSTRAINT pseudonym_question_answered_check
        CHECK ((state = 'open') = (answered_at IS NULL))
);
CREATE INDEX pseudonym_question_merge_idx ON pix.pseudonym_question (merge_id)
    WHERE merge_id IS NOT NULL;
CREATE UNIQUE INDEX pseudonym_question_open_key ON pix.pseudonym_question (value)
    WHERE state = 'open';

-- The records taken out before this file, each followed to the one that replaced it. A
-- pseudonym that was made while the record was in its person can be of either patient, as
-- they are now. A current one stays until the steward answers, since the patient's record is
-- read by it. A former one is set aside, and so is one whose person the undo of a merge left
-- without a record: nobody is shown it, and the first patient is whose record was there too.
DO $$
DECLARE
    doubt record;
    holder uuid;
BEGIN
    FOR doubt IN
        WITH RECURSIVE same (action, id) AS (
            SELECT s.id, s.record_id FROM pix.steward_action s WHERE s.kind = 'separate'
            UNION
            SELECT a.action, r.id FROM same a JOIN pix.source_record r ON r.replaced_by = a.id
        ), now (action, id) AS (
            SELECT s.id, s.record_id FROM pix.steward_action s WHERE s.kind = 'separate'
            UNION
            SELECT n.action, r.replaced_by FROM now n JOIN pix.source_record r ON r.id = n.id
            WHERE r.replaced_by IS NOT NULL
        ), doubt AS (
            SELECT p.value, p.minted_at, p.person_id AS holder, s.id AS action, s.at,
                   s.person_id AS taken_from, l.person_id AS second_person
            FROM pix.steward_action s
            JOIN now n ON n.action = s.id
            JOIN pix.link l ON l.record_id = n.id AND upper_inf(l.valid)
            JOIN same a ON a.action = s.id
            JOIN pix.link w ON w.record_id = a.id
            JOIN pix.pseudonym p ON p.person_id = w.person_id AND w.valid @> p.minted_at
                                AND NOT p.returned AND p.minted_at < s.at
        ), up (named, id, merged_into) AS (
            SELECT p.id, p.id, p.merged_into FROM pix.person p
            WHERE p.id IN (SELECT holder FROM doubt UNION SELECT taken_from FROM doubt)
            UNION
            SELECT u.named, p.id, p.merged_into FROM up u JOIN pix.person p ON p.id = u.merged_into
        ), shown AS (
            SELECT d.*, h.id AS person,
                   NOT EXISTS (SELECT 1 FROM pix.link o
                               WHERE o.person_id = h.id AND upper_inf(o.valid)) AS empty,
                   f.id = h.id AS theirs
            FROM doubt d
            JOIN up h ON h.named = d.holder AND h.merged_into IS NULL
            LEFT JOIN up f ON f.named = d.taken_from AND f.merged_into IS NULL
        )
        SELECT DISTINCT ON (d.value) d.value, d.empty OR d.person <> d.holder AS aside,
               CASE WHEN NOT d.empty THEN d.person ELSE (
                   SELECT l.person_id FROM pix.link w
                   JOIN pix.link l ON l.record_id = w.record_id AND upper_inf(l.valid)
                   WHERE w.person_id = d.holder AND w.valid @> d.minted_at
                     AND l.person_id <> d.second_person
                   ORDER BY w.record_id LIMIT 1) END AS first_person,
               d.second_person
        FROM shown d
        WHERE d.person <> d.second_person AND (d.theirs OR d.empty)
        ORDER BY d.value, d.at DESC, d.action DESC, d.second_person
    LOOP
        IF doubt.aside THEN
            INSERT INTO pix.person DEFAULT VALUES RETURNING id INTO holder;
            PERFORM pix.hand_over(doubt.value, holder, true);
        END IF;
        INSERT INTO pix.pseudonym_question (value, first_person, second_person, aside)
        VALUES (doubt.value, doubt.first_person, doubt.second_person, doubt.aside);
    END LOOP;
END
$$;
