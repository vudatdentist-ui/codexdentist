CREATE INDEX cd_patient_name ON public."Patient" USING gin (cd_search.fold("fullName") cd_search.gin_trgm_ops);
CREATE INDEX cd_patient_phone ON public."Patient" USING gin (phone cd_search.gin_trgm_ops);
