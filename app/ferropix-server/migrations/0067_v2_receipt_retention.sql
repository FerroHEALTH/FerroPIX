-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- A receipt is kept for the retention of docs/architecture.md section 7
-- and then deleted. The receipts are written in the order they arrive, so
-- a block range index on the arrival finds the oldest without a scan of
-- the table, and an ITI-8 message writes nothing to it: the ranges the
-- table grows into stay unsummarized until a vacuum summarizes them. No
-- specification governs the receipts: our own design.

CREATE INDEX v2_receipt_received_brin ON pix.v2_receipt USING brin (received_at);
