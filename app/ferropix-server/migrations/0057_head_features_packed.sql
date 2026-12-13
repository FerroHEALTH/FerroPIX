-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The head's scoring features move from compact JSON to the packed layout of
-- `matching::features` (#1078): a feed reads about 300 of them a revision
-- and parsed each with a JSON parser, where the packed layout reads in one
-- pass. The column becomes bytea. Dropping and adding a column rewrites no
-- row, so the old text goes with the drop and every head is left without
-- features; the server refills every head whose features_version is not its
-- own after the migrations, as 0040 set up, and a server that does not
-- migrate refuses to start until then. No specification governs the
-- features: our own design.

ALTER TABLE pix.record_block
    DROP COLUMN features,
    ADD COLUMN features bytea;
