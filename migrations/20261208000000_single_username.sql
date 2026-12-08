UPDATE account SET username = TRIM(display_name) WHERE LENGTH(TRIM(display_name)) >= 2;
ALTER TABLE account DROP COLUMN display_name;
