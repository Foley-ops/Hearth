-- Generated from migrations/0039_mcp_connection.sql by db::postgres::translate. Do not edit.
-- Connected AI apps (AI_INTEGRATION §3.3). 0035 created mcp_connection from §8 but nothing ever
-- wrote it; rebuild it with who created it (the app acts as that guardian), how it connects, the
-- admin acknowledgment and when it was revoked. OAuth connections (hosted) carry no Hearth token.
DROP INDEX mcp_connection_token;
DROP TABLE mcp_connection;
CREATE TABLE mcp_connection (id TEXT PRIMARY KEY, household_id TEXT NOT NULL REFERENCES household(id),
  created_by TEXT NOT NULL REFERENCES app_user(id),
  app_name TEXT NOT NULL,
  scope TEXT NOT NULL CHECK (scope IN ('read','draft','admin')),
  transport TEXT NOT NULL CHECK (transport IN ('stdio','http','oauth')),
  token_hash TEXT,
  oauth_client_id TEXT,
  admin_acknowledged_at TEXT,
  created_at TEXT NOT NULL, expires_at TEXT NOT NULL, last_used_at TEXT,
  revoked_at TEXT, revoked_by TEXT,
  CHECK ((transport = 'oauth') = (token_hash IS NULL)),
  CHECK (scope <> 'admin' OR admin_acknowledged_at IS NOT NULL));
CREATE UNIQUE INDEX mcp_connection_token ON mcp_connection(token_hash);
CREATE INDEX mcp_connection_by_household ON mcp_connection(household_id, created_at);
