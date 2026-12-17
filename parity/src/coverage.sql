    AND NOT EXISTS (
        SELECT FROM pg_class WHERE relnamespace = 'public'::regnamespace AND relkind = 'r'
          AND (pg_has_role(relowner, 'USAGE')
               OR has_table_privilege(oid, 'DELETE,TRUNCATE,TRIGGER')
               OR has_any_column_privilege(oid, 'INSERT,UPDATE'))
    )
