-- Generated from migrations/0043_block_tombstone.sql by db::postgres::translate. Do not edit.
-- Deleted schedule blocks keep their done/skipped history (ADR-170). Deleting a block that has a done or
-- skipped occurrence sets deleted_at instead of removing the row, so its lanes, exceptions and
-- block_status_event rows stay. Every schedule view hides it; the Progress habits charts (D1, D2) still
-- count its done and skipped occurrences. A block with no such history is still removed outright.
ALTER TABLE schedule_block ADD COLUMN deleted_at TEXT;
