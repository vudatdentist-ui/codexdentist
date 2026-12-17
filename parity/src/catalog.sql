-- Compare public DDL by name and definition. OIDs and physical column gaps change on restore.
WITH tables AS (
    SELECT * FROM pg_class WHERE relnamespace = 'public'::regnamespace AND relkind = 'r'
), objects AS (
    SELECT ROW('table', relname, relpersistence, relrowsecurity, relforcerowsecurity)::text AS item
    FROM tables
    UNION ALL
    SELECT ROW('column', c.relname, row_number() OVER (PARTITION BY c.oid ORDER BY a.attnum),
               a.attname, format_type(a.atttypid, a.atttypmod), a.attnotnull, a.attidentity,
               a.attgenerated, a.attcollation::regcollation, pg_get_expr(d.adbin, c.oid))::text
    FROM tables c JOIN pg_attribute a ON a.attrelid = c.oid
    LEFT JOIN pg_attrdef d ON d.adrelid = c.oid AND d.adnum = a.attnum
    WHERE a.attnum > 0 AND NOT a.attisdropped
    UNION ALL
    SELECT ROW('constraint', c.relname, k.conname, k.convalidated, pg_get_constraintdef(k.oid))::text
    FROM tables c JOIN pg_constraint k ON k.conrelid = c.oid
    UNION ALL
    SELECT ROW('index', pg_get_indexdef(i.indexrelid), i.indisvalid, i.indisready)::text
    FROM tables c JOIN pg_index i ON i.indrelid = c.oid
    UNION ALL
    SELECT ROW('trigger', t.tgenabled, pg_get_triggerdef(t.oid))::text
    FROM tables c JOIN pg_trigger t ON t.tgrelid = c.oid WHERE NOT t.tgisinternal
    UNION ALL
    SELECT ROW('function', pg_get_functiondef(p.oid))::text FROM pg_proc p
    WHERE p.pronamespace = 'public'::regnamespace
    UNION ALL
    SELECT ROW('enum', t.typname, array_agg(e.enumlabel ORDER BY e.enumsortorder))::text
    FROM pg_type t JOIN pg_enum e ON e.enumtypid = t.oid
    WHERE t.typnamespace = 'public'::regnamespace GROUP BY t.typname
    UNION ALL
    SELECT ROW('policy', p.*)::text FROM pg_policies p WHERE schemaname = 'public'
)
SELECT item FROM objects ORDER BY item COLLATE "C"
