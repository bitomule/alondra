CREATE TABLE IF NOT EXISTS provider_binding_controls(
 binding_id TEXT PRIMARY KEY REFERENCES provider_bindings(id),
 capabilities INTEGER NOT NULL CHECK(capabilities BETWEEN 1 AND 511)
);
