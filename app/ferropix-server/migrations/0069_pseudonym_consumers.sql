-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The clients that read and mint a pseudonymisation domain's pseudonyms
-- through ITI-83 (#1259), in place of the one 0024 gave it. A clinical
-- domain has more than one: the clinical record and the interface engine in
-- front of it ask for the same person's pseudonym, each with a client of its
-- own, so each has its own credential and its own access record. The one
-- client a domain had is the first of its list. A client that only looks a
-- patient up, such as a query over many patients, is named as a reader: it
-- never causes a pseudonym, so a question about a person nobody registered
-- leaves nothing behind. No specification governs who
-- reads a pseudonym: our own design.

ALTER TABLE pix.pseudonym_domain
    ADD COLUMN consumer_client_ids text[] NOT NULL DEFAULT '{}',
    ADD COLUMN reader_client_ids text[] NOT NULL DEFAULT '{}';

UPDATE pix.pseudonym_domain
SET consumer_client_ids = ARRAY[consumer_client_id]
WHERE consumer_client_id IS NOT NULL;

ALTER TABLE pix.pseudonym_domain
    DROP COLUMN consumer_client_id,
    ADD CONSTRAINT pseudonym_domain_clients_check CHECK (
        array_position(consumer_client_ids || reader_client_ids, NULL) IS NULL
        AND array_position(consumer_client_ids || reader_client_ids, '') IS NULL
        AND NOT consumer_client_ids && reader_client_ids
    );
