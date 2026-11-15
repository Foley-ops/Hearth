-- A plugin's "Allow in AI apps" switch in Settings → Plugins (Plugin API v1 §9, ADR-172). Off by
-- default: a plugin's actions are MCP tools only after the guardian turns it on, and an update that
-- adds tools turns it off again.
ALTER TABLE plugin_install ADD COLUMN mcp_allowed INTEGER NOT NULL DEFAULT 0;
