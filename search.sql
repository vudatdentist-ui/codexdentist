-- Apply once in the clinic database, as its owner. No table data is rewritten.
CREATE SCHEMA cd_search;
REVOKE ALL ON SCHEMA cd_search FROM PUBLIC;
CREATE EXTENSION pg_trgm WITH SCHEMA cd_search;

-- Strip only Vietnamese tone and vowel marks after canonical decomposition.
CREATE FUNCTION cd_search.fold(text) RETURNS text
LANGUAGE sql IMMUTABLE PARALLEL SAFE
RETURN CASE WHEN octet_length($1)=char_length($1) THEN lower($1 COLLATE pg_catalog."C")
       ELSE lower(translate(normalize($1, NFD), U&'\0110\0111\0300\0301\0303\0309\0323\0302\0306\031B', 'dd') COLLATE pg_catalog."unicode") COLLATE pg_catalog."C" END;

CREATE FUNCTION cd_search.pattern(text) RETURNS text
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
RETURN '%' || replace(replace(replace(nullif($1,''), '\', '\\'), '%', '\%'), '_', '\_') || '%';
