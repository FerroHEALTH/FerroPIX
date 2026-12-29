-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The trace of the own number of each erased record (#1352, GDPR Art. 9(2)(h) and
-- 17(3)), so that a source that sends it again does not undo the erasure. It is an
-- HMAC under a key the store does not hold, whose id is `key_id`, over the number and
-- the system of its domain: a domain made anew after a restore has another id.
-- A trace goes `[erasure] keep_numbers` after the last message with its number.
-- No specification governs it: our own design.
CREATE TABLE pix.erased_number (
    trace bytea PRIMARY KEY,
    key_id bytea NOT NULL,
    system text NOT NULL,
    erased_at timestamptz NOT NULL DEFAULT now(),
    refused_at timestamptz,
    CONSTRAINT erased_number_trace_check CHECK (octet_length(trace) = 32)
);
