-- PostgreSQL 17, search_path=pg_catalog. Pin the public schema and integrity rules verified on both clean and upgraded copies.
WITH definitions AS (
    SELECT 'trigger' kind, pg_get_triggerdef(t.oid) value
    FROM pg_trigger t JOIN pg_class c ON c.oid=t.tgrelid
    WHERE c.relnamespace='public'::regnamespace AND NOT t.tgisinternal
    UNION ALL
    SELECT 'routine', replace(pg_get_functiondef(oid), E'\r\n', E'\n')
    FROM pg_proc WHERE pronamespace='public'::regnamespace
    UNION ALL
    SELECT 'constraint', ROW(conrelid::regclass::text,conname,convalidated,pg_get_constraintdef(oid))::text
    FROM pg_constraint WHERE connamespace='public'::regnamespace
      AND conrelid <> coalesce(to_regclass('public._prisma_migrations')::oid,0)
    UNION ALL
    SELECT 'enum', ROW(t.typname,e.enumlabel,e.enumsortorder)::text
    FROM pg_enum e JOIN pg_type t ON t.oid=e.enumtypid WHERE t.typnamespace='public'::regnamespace
    UNION ALL
    SELECT 'index', ROW(i.indisvalid,i.indisready,pg_get_indexdef(i.indexrelid))::text
    FROM pg_index i JOIN pg_class c ON c.oid=i.indrelid
    WHERE c.relnamespace='public'::regnamespace AND c.relname <> '_prisma_migrations'
      AND NOT (i.indisvalid AND i.indisready AND pg_get_indexdef(i.indexrelid) IN (
          'CREATE INDEX cd_patient_name ON public."Patient" USING gin (cd_search.fold("fullName") cd_search.gin_trgm_ops)',
          'CREATE INDEX cd_patient_phone ON public."Patient" USING gin (phone cd_search.gin_trgm_ops)',
          'CREATE INDEX cd_patient_directory ON public."Patient" USING btree ("organizationId", "clinicId", "fullName", id)',
          'CREATE INDEX cd_patient_visits ON public."Appointment" USING btree ("patientId", "clinicId", "startsAt")',
          'CREATE INDEX cd_open_visits ON public."Appointment" USING btree ("clinicId", "startsAt") WHERE (status = ANY (ARRAY[''ARRIVED''::public."AppointmentStatus", ''IN_CHAIR''::public."AppointmentStatus"]))'
      ))
    UNION ALL
    SELECT 'default', ROW(c.relname,a.attname,pg_get_expr(d.adbin,d.adrelid))::text
    FROM pg_attrdef d JOIN pg_class c ON c.oid=d.adrelid JOIN pg_attribute a ON a.attrelid=c.oid AND a.attnum=d.adnum
    WHERE c.relnamespace='public'::regnamespace AND c.relname <> '_prisma_migrations'
), cols AS (
    SELECT c.relname, a.attname, format_type(a.atttypid, a.atttypmod) AS typ,
           a.attnotnull, a.attnum
    FROM pg_class c JOIN pg_attribute a ON a.attrelid = c.oid
    WHERE c.relnamespace = 'public'::regnamespace AND c.relkind = 'r'
      AND c.relname <> '_prisma_migrations' AND a.attnum > 0 AND NOT a.attisdropped
)
SELECT count(DISTINCT relname) = 97 AND count(*) = 1184
    AND current_database()::text = $1
    AND EXISTS (SELECT FROM pg_extension WHERE extname='pg_trgm' AND extnamespace='cd_search'::regnamespace)
    AND NOT has_schema_privilege(current_user,'cd_search','CREATE')
    AND (SELECT count(*)=2 FROM pg_proc p
         WHERE p.pronamespace='cd_search'::regnamespace AND p.proname IN ('fold','pattern')
           AND encode(sha256(convert_to(pg_get_functiondef(p.oid),'UTF8')),'hex') IN (
               '6a25f6bb4d2c487a4c6e7056afd3ca47c1892f47bafa1ed0404a1ff0d97df560',
               '1a4d5c84bc86fe4d6ef1f5f747ed4cd3da70c3f522823d5b207d8b19edb2b820'))
    AND current_setting('server_encoding') = 'UTF8'
    AND encode(sha256(convert_to(string_agg(ROW(relname, attname, typ, attnotnull)::text,
        E'\n' ORDER BY relname COLLATE "C", attnum), 'UTF8')), 'hex')
        = '3c74448c40e755fc93217c4f3b7ff34a7cffa593d7407ef900a727ccaf58561c'
    AND NOT EXISTS (
        SELECT FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'
          AND (n.nspname <> 'public' OR c.relkind NOT IN ('r', 'i'))
    )
    AND NOT EXISTS (SELECT FROM pg_largeobject_metadata)
    AND (SELECT encode(sha256(convert_to(string_agg(ROW(kind,value)::text, E'\n' ORDER BY kind COLLATE "C",value COLLATE "C"), 'UTF8')), 'hex')
        FROM definitions) = '0a791e103eb9d4808123d352e25b877e79185fd3687748913d60c0db999ee866'
    AND NOT EXISTS (
        SELECT FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid
        WHERE c.relnamespace = 'public'::regnamespace AND t.tgenabled <> 'O'
    )
    AND NOT EXISTS (SELECT FROM pg_roles WHERE rolname = current_user AND (rolsuper OR rolbypassrls))
FROM cols
