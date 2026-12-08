-- Changes after 1.1.4. All incremental SQL before the next release tag lives in this file.

-- tron:migration:0025_capability_queue_install
-- Support asynchronous capability center install/update items in the durable queue.
ALTER TABLE capability_queue_items ADD COLUMN release_id TEXT;
ALTER TABLE capability_queue_items ADD COLUMN expected_installed_version TEXT;
ALTER TABLE capability_queue_items ADD COLUMN user_code TEXT;
