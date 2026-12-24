-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- A message that says who a person is waits until its recipient takes it
-- (#1264). A subscription in error is sent to again, so the one message it was
-- given up on waits too when nothing was delivered after it, and starts anew.
-- A message for a deleted subscription waits for nobody and is settled.
--
-- The sender reads the first waiting message of each recipient alone, by the
-- order they were written in. A row's id is made as the row is written, while
-- its transaction holds the person's lock, and created_at is when the
-- transaction began, so the id orders the messages of one person and the time
-- may not. The indexes follow that. No specification governs the order: our own
-- design.

UPDATE pix.outbox o
SET abandoned_at = NULL, attempts = 0, next_at = now()
FROM pix.subscription s
WHERE s.id = o.subscription_id AND s.status = 'error' AND s.deleted_at IS NULL
  AND o.abandoned_at IS NOT NULL
  AND NOT EXISTS (
      SELECT 1 FROM pix.outbox d
      WHERE d.subscription_id = o.subscription_id AND d.delivered_at IS NOT NULL AND d.id > o.id);

UPDATE pix.outbox o
SET abandoned_at = now()
FROM pix.subscription s
WHERE s.id = o.subscription_id AND s.deleted_at IS NOT NULL
  AND o.delivered_at IS NULL AND o.abandoned_at IS NULL;

DROP INDEX pix.outbox_due_idx;
DROP INDEX pix.outbox_subscription_pending_idx;
DROP INDEX pix.outbox_consumer_pending_idx;

CREATE INDEX outbox_answer_waiting_idx ON pix.outbox (next_at)
    WHERE channel = 'xcpd' AND delivered_at IS NULL AND abandoned_at IS NULL;
CREATE INDEX outbox_subscription_waiting_idx ON pix.outbox (subscription_id, id)
    WHERE subscription_id IS NOT NULL AND delivered_at IS NULL AND abandoned_at IS NULL;
CREATE INDEX outbox_consumer_waiting_idx ON pix.outbox (consumer, id)
    WHERE consumer IS NOT NULL AND delivered_at IS NULL AND abandoned_at IS NULL;
