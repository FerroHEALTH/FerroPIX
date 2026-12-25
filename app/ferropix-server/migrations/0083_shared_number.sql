-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The numbers more persons hold than one number can belong to (#1273). A feed
-- writes the row when it finds a number of an authoritative domain at more
-- persons than the matching trusts, and an hourly pass deletes it once fewer
-- hold it. While the row stands the number joins nobody, queues no pair and
-- contradicts no other. The value is kept as a carried identifier keeps it, so
-- a key change reseals it alone. seq grows with every row, so its largest value
-- and the count tell a server whether the numbers it keeps are still these. No
-- specification governs the table: our own design.

CREATE TABLE pix.shared_number (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    seq bigint GENERATED ALWAYS AS IDENTITY,
    domain_id uuid NOT NULL REFERENCES pix.identifier_domain (id),
    identifier_hmac bytea NOT NULL,
    identifier_sealed bytea,
    identifier_value text,
    key_id bytea NOT NULL,
    noted_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT shared_number_seq_key UNIQUE (seq),
    CONSTRAINT shared_number_key UNIQUE (domain_id, identifier_hmac),
    CONSTRAINT shared_number_hmac_check CHECK (octet_length(identifier_hmac) = 32),
    CONSTRAINT shared_number_value_check
        CHECK ((identifier_sealed IS NULL) <> (identifier_value IS NULL)),
    CONSTRAINT shared_number_key_id_check CHECK (octet_length(key_id) = 16)
);
