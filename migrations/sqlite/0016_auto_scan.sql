-- Periodic reconciliation (LIB-01.4, ADR 0026): a referenced folder can be
-- rescanned automatically every N minutes. NULL: only manual scans.
ALTER TABLE storage_roots ADD COLUMN auto_scan_minutes INTEGER
    CHECK (auto_scan_minutes IS NULL OR auto_scan_minutes BETWEEN 5 AND 10080);
