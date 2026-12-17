-- Phase 7b: custom fields on built-in records.
--
-- Each built-in record type (lead, customer, opportunity, task) gets one
-- hidden "entity module" in custom_modules that holds its custom field
-- definitions and form layout, so the field engine of Phase 7a (types,
-- formulas, required/unique rules, conditional visibility) applies
-- unchanged. Values live in a custom_data column on the record's own table.

ALTER TABLE custom_modules
    ADD COLUMN entity text CHECK (entity IN ('lead', 'customer', 'opportunity', 'task'));

-- An entity module is addressed by the entity name; the names are reserved
-- for them, so rename any user module that already took one.
UPDATE custom_modules SET key = key || '_records'
 WHERE entity IS NULL AND key IN ('lead', 'customer', 'opportunity', 'task');
ALTER TABLE custom_modules
    ADD CONSTRAINT custom_modules_entity_key CHECK (
        CASE WHEN entity IS NULL THEN key NOT IN ('lead', 'customer', 'opportunity', 'task')
             ELSE key = entity END);

-- Record number prefixes only matter for user modules.
DROP INDEX custom_modules_prefix_uq;
CREATE UNIQUE INDEX custom_modules_prefix_uq ON custom_modules (company_id, number_prefix)
    WHERE deleted_at IS NULL AND entity IS NULL;

ALTER TABLE leads ADD COLUMN custom_data jsonb NOT NULL DEFAULT '{}'
    CHECK (jsonb_typeof(custom_data) = 'object');
ALTER TABLE customers ADD COLUMN custom_data jsonb NOT NULL DEFAULT '{}'
    CHECK (jsonb_typeof(custom_data) = 'object');
ALTER TABLE opportunities ADD COLUMN custom_data jsonb NOT NULL DEFAULT '{}'
    CHECK (jsonb_typeof(custom_data) = 'object');
ALTER TABLE tasks ADD COLUMN custom_data jsonb NOT NULL DEFAULT '{}'
    CHECK (jsonb_typeof(custom_data) = 'object');
