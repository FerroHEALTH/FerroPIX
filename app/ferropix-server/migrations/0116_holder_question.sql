-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- A message about another person under a number of a `local` domain waits for a steward
-- (#1428). A question is about one record and one other person. What waits is the message as
-- it was read, sealed under the store's key for its row, since it can be of somebody the
-- store has no record of. It goes with the answer, and with the record when that is erased.
-- `standing` says on the record that a question was asked and holds, so that a feed learns it
-- from the row it locks. No specification governs this: our own design.

ALTER TABLE pix.source_record ADD COLUMN standing boolean NOT NULL DEFAULT false;

CREATE TABLE pix.holder_question (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    record_id uuid NOT NULL REFERENCES pix.source_record (id) ON DELETE CASCADE,
    state text NOT NULL DEFAULT 'open',
    asked_at timestamptz NOT NULL DEFAULT now(),
    last_at timestamptz NOT NULL DEFAULT now(),
    times integer NOT NULL DEFAULT 1,
    -- Whether what waits reports a death, so that a steward reads it first.
    death boolean NOT NULL DEFAULT false,
    answered_at timestamptz,
    -- The version of the record that the answer "one patient" wrote.
    answered_version integer,
    -- Keyed digests of the first given names of a person who was said to be another one.
    given bytea[],
    -- The patient the record held before both were said to be one, sealed for this row.
    before_sealed bytea,
    key_id bytea,
    CONSTRAINT holder_question_state_check CHECK (state IN ('open', 'one', 'another')),
    CONSTRAINT holder_question_before_check CHECK ((before_sealed IS NULL) = (key_id IS NULL))
);
CREATE INDEX holder_question_record_idx ON pix.holder_question (record_id);
CREATE INDEX holder_question_open_idx ON pix.holder_question (death DESC, asked_at, id)
    WHERE state = 'open';

CREATE TABLE pix.waiting_message (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    question_id uuid NOT NULL REFERENCES pix.holder_question (id) ON DELETE CASCADE,
    received_at timestamptz NOT NULL DEFAULT now(),
    actor text NOT NULL,
    channel text NOT NULL,
    request_id text,
    zone_seconds integer,
    stated bytea,
    message_sealed bytea NOT NULL,
    key_id bytea NOT NULL,
    CONSTRAINT waiting_message_channel_check CHECK (channel IN ('fhir', 'v2'))
);
CREATE INDEX waiting_message_question_idx ON pix.waiting_message (question_id, id);
