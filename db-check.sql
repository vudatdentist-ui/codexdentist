-- Read-only aggregate diagnostics. No query text, identifiers, rows or session details.
BEGIN READ ONLY;
SET LOCAL search_path=pg_catalog;
SET LOCAL statement_timeout='3s';
SELECT json_build_object(
  'size_bytes',pg_database_size(datname),
  'connections',numbackends,'deadlocks',deadlocks,'temp_bytes',temp_bytes,
  'block_hit_percent',round(100.0*blks_hit/nullif(blks_hit+blks_read,0),2),
  'waiting_locks',(SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock'),
  'invalid_indexes',(SELECT count(*) FROM pg_index i JOIN pg_class c ON c.oid=i.indrelid
      WHERE c.relnamespace='public'::regnamespace AND NOT (i.indisvalid AND i.indisready)),
  'index_scans',(SELECT json_object_agg(indexrelname,idx_scan ORDER BY indexrelname) FROM pg_stat_user_indexes
      WHERE schemaname='public' AND indexrelname IN ('cd_patient_name','cd_patient_phone','cd_patient_visits','cd_open_visits','cd_patient_directory')),
  'stats_since',stats_reset
) FROM pg_stat_database WHERE datname=current_database();
COMMIT;
