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

-- One pseudonym and the patients it can be of (#1473): the first, who has it or whose record was
-- there too, and each other one, any of whom can be erased since. `aside`
-- says that it is named at nobody meanwhile. One that is a patient's current one is not, for it
-- stays with the first until the answer, since the
-- record of the patient is read by it (#1470, #1472). `merge_id` is the merge that gave it to the
-- patient of the answer, whose undo asks again. `by_steward` tells the answer of a steward from a
-- question that closed itself, since a wrong one can be answered again. `stated_at` orders what a subscriber was told of
-- the pseudonym, and `stated_in` is the transaction whose messages carry an answer.
CREATE TABLE pix.pseudonym_question (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    value uuid NOT NULL REFERENCES pix.pseudonym (value) ON DELETE CASCADE,
    first_person uuid REFERENCES pix.person (id) ON DELETE SET NULL,
    aside boolean NOT NULL,
    state text NOT NULL DEFAULT 'open',
    asked_at timestamptz NOT NULL DEFAULT now(),
    answered_at timestamptz,
    merge_id uuid REFERENCES pix.merge (id) ON DELETE SET NULL,
    by_steward boolean NOT NULL DEFAULT false,
    stated_at timestamptz NOT NULL,
    stated_in xid8 NOT NULL,
    CONSTRAINT pseudonym_question_state_check
        CHECK (state IN ('open', 'first', 'other', 'neither')),
    CONSTRAINT pseudonym_question_answered_check
        CHECK ((state = 'open') = (answered_at IS NULL))
);
CREATE INDEX pseudonym_question_merge_idx ON pix.pseudonym_question (merge_id)
    WHERE merge_id IS NOT NULL;
CREATE UNIQUE INDEX pseudonym_question_open_key ON pix.pseudonym_question (value)
    WHERE state = 'open';
CREATE INDEX pseudonym_question_value_idx ON pix.pseudonym_question (value, stated_at);
CREATE INDEX pseudonym_question_first_idx ON pix.pseudonym_question (first_person);
CREATE TABLE pix.pseudonym_question_other (
    question uuid NOT NULL REFERENCES pix.pseudonym_question (id) ON DELETE CASCADE,
    person uuid NOT NULL REFERENCES pix.person (id) ON DELETE CASCADE,
    PRIMARY KEY (question, person)
);
CREATE INDEX pseudonym_question_other_person_idx ON pix.pseudonym_question_other (person);

-- What is said of a pseudonym is always later than what was said of it before, also when the
-- clock was set back. A statement that is made again without another answer clears `stated_in`.
CREATE FUNCTION pix.question_stated() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    NEW.stated_at := greatest(
        clock_timestamp(),
        (SELECT max(q.stated_at) + interval '1 microsecond'
         FROM pix.pseudonym_question q WHERE q.value = NEW.value));
    NEW.stated_in := pg_current_xact_id();
    RETURN NEW;
END
$$;
CREATE TRIGGER pseudonym_question_asked BEFORE INSERT ON pix.pseudonym_question
    FOR EACH ROW EXECUTE FUNCTION pix.question_stated();
CREATE TRIGGER pseudonym_question_stated BEFORE UPDATE ON pix.pseudonym_question
    FOR EACH ROW WHEN (NEW.stated_in IS NULL
        OR (OLD.state, OLD.aside) IS DISTINCT FROM (NEW.state, NEW.aside))
    EXECUTE FUNCTION pix.question_stated();

-- Whether a message says that a pseudonym is no longer in question, or whose it is. Such a
-- statement is sent once, so an operator who passes over the message is warned.
ALTER TABLE pix.outbox ADD COLUMN decides boolean NOT NULL DEFAULT false;

-- A load of the patients in question alone, which the upgrade begins for every subscription
-- that carries the domain of one. A load that was not over begins anew with every patient.
ALTER TABLE pix.pseudonym_load ADD COLUMN questions boolean NOT NULL DEFAULT false;

-- The records a steward took out before this file, and those that left by a number their Source
-- corrected, each followed to the one that replaced it. A
-- pseudonym that was made while the record was in its person can be of either patient, as
-- they are now, and so can the current one of the person the record left, whoever it was
-- made for: results of both were filed under it. A current one stays until the steward answers,
-- since the patient's record is read by it. A former one is set aside, and so is one whose person the undo of a merge left
-- without a record: nobody is shown it, and the first patient is whose record was there too.
DO $$
DECLARE
    asked record;
    nobody uuid;
    opened uuid;
BEGIN
    FOR asked IN
        WITH RECURSIVE same (action, id) AS (
            SELECT s.id, s.record_id FROM pix.steward_action s WHERE s.kind IN ('separate', 'correct-number')
            UNION
            SELECT a.action, r.id FROM same a JOIN pix.source_record r ON r.replaced_by = a.id
        ), now (action, id) AS (
            SELECT s.id, s.record_id FROM pix.steward_action s WHERE s.kind IN ('separate', 'correct-number')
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
            JOIN pix.pseudonym p ON p.person_id = w.person_id AND NOT p.returned
                                AND p.minted_at < s.at AND (w.valid @> p.minted_at
                                    OR w.person_id = s.person_id)
            UNION
            SELECT p.value, p.minted_at, CASE WHEN c.current THEN s.person_id ELSE h.id END,
                   s.id, s.at, s.person_id, l.person_id
            FROM pix.steward_action s
            JOIN now n ON n.action = s.id
            JOIN pix.link l ON l.record_id = n.id AND upper_inf(l.valid)
            JOIN pix.person h ON h.merged_into = s.person_id AND h.changed_at < s.at
            JOIN pix.pseudonym p ON p.person_id = h.id AND p.returned
            CROSS JOIN LATERAL (
                SELECT NOT EXISTS (SELECT 1 FROM pix.pseudonym o
                                   WHERE o.person_id = s.person_id AND o.domain_id = p.domain_id)
                       AND NOT EXISTS (
                           SELECT 1 FROM pix.person k JOIN pix.pseudonym g ON g.person_id = k.id
                           WHERE k.merged_into = s.person_id AND g.returned
                             AND g.domain_id = p.domain_id
                             AND (k.changed_at, k.id) > (h.changed_at, h.id)) AS current) c
            WHERE c.current OR EXISTS (
                SELECT 1 FROM same a JOIN pix.steward_action r ON r.record_id = a.id
                JOIN pix.merge m ON m.id = r.merge_id AND m.merged_id = h.id
                WHERE a.action = s.id AND r.kind = 'pseudonym-return')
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
        ), latest AS (
            SELECT DISTINCT ON (d.value) d.value, d.empty OR d.person <> d.holder AS aside,
                   CASE WHEN NOT d.empty THEN d.person ELSE (
                       SELECT l.person_id FROM pix.link w
                       JOIN pix.link l ON l.record_id = w.record_id AND upper_inf(l.valid)
                       WHERE w.person_id = d.holder AND w.valid @> d.minted_at
                         AND l.person_id <> d.second_person
                       ORDER BY w.record_id LIMIT 1) END AS first_person
            FROM shown d
            WHERE d.person <> d.second_person AND (d.theirs OR d.empty)
            ORDER BY d.value, d.at DESC, d.action DESC, d.second_person
        )
        SELECT q.value, q.aside, q.first_person,
               ARRAY(SELECT DISTINCT d.second_person FROM shown d
                     WHERE d.value = q.value AND d.person <> d.second_person
                       AND (d.theirs OR d.empty)
                       AND d.second_person IS DISTINCT FROM q.first_person) AS others
        FROM latest q ORDER BY q.value
    LOOP
        IF asked.aside THEN
            INSERT INTO pix.person DEFAULT VALUES RETURNING id INTO nobody;
            PERFORM pix.hand_over(asked.value, nobody, true);
        END IF;
        INSERT INTO pix.pseudonym_question (value, first_person, aside)
        VALUES (asked.value, asked.first_person, asked.aside) RETURNING id INTO opened;
        INSERT INTO pix.pseudonym_question_other (question, person)
        SELECT opened, unnest(asked.others);
    END LOOP;
    UPDATE pix.pseudonym_load l
    SET questions = l.done_at IS NOT NULL, after_person = NULL, asked_at = now(), done_at = NULL
    WHERE EXISTS (SELECT 1 FROM pix.pseudonym_question q
                  JOIN pix.pseudonym p ON p.value = q.value
                  WHERE p.domain_id = l.domain_id);
END
$$;
