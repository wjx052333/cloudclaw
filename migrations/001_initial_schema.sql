-- 启用 pgvector 扩展
CREATE EXTENSION IF NOT EXISTS vector;
CREATE EXTENSION IF NOT EXISTS pg_trgm;

-- 应用专用角色（无 SUPERUSER，无 BYPASSRLS）
DO $$
BEGIN
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'cloudclaw_app') THEN
        CREATE ROLE cloudclaw_app LOGIN PASSWORD 'cloudclaw_dev';
    END IF;
END $$;

GRANT CONNECT ON DATABASE cloudclaw TO cloudclaw_app;
GRANT USAGE ON SCHEMA public TO cloudclaw_app;

-- 租户表
CREATE TABLE IF NOT EXISTS tenants (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name         TEXT NOT NULL,
    status       TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'suspended', 'deleted')),
    config_json  JSONB NOT NULL DEFAULT '{}',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- 会话状态表
CREATE TABLE IF NOT EXISTS sessions (
    id           TEXT PRIMARY KEY,
    tenant_id    UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    channel      TEXT NOT NULL,
    data_json    JSONB NOT NULL DEFAULT '{}',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX sessions_tenant_idx ON sessions(tenant_id);

-- 审计日志表
CREATE TABLE IF NOT EXISTS audit_logs (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id    UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    event_type   TEXT NOT NULL,
    tool_name    TEXT,
    args_hash    TEXT,
    result_code  TEXT,
    duration_ms  INTEGER,
    ts           TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX audit_logs_tenant_ts_idx ON audit_logs(tenant_id, ts DESC);

-- 失败任务表（DLQ 持久化）
CREATE TABLE IF NOT EXISTS failed_tasks (
    id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id      UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    session_id     TEXT,
    message_json   JSONB NOT NULL,
    error_message  TEXT NOT NULL,
    retry_count    INTEGER NOT NULL DEFAULT 0,
    failed_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX failed_tasks_tenant_idx ON failed_tasks(tenant_id);

-- RLS 策略（所有租户数据表）
ALTER TABLE sessions    ENABLE ROW LEVEL SECURITY;
ALTER TABLE audit_logs  ENABLE ROW LEVEL SECURITY;
ALTER TABLE failed_tasks ENABLE ROW LEVEL SECURITY;

CREATE POLICY tenant_isolation ON sessions
    AS PERMISSIVE FOR ALL TO cloudclaw_app
    USING (tenant_id = current_setting('app.tenant_id', true)::UUID)
    WITH CHECK (tenant_id = current_setting('app.tenant_id', true)::UUID);

CREATE POLICY tenant_isolation ON audit_logs
    AS PERMISSIVE FOR ALL TO cloudclaw_app
    USING (tenant_id = current_setting('app.tenant_id', true)::UUID)
    WITH CHECK (tenant_id = current_setting('app.tenant_id', true)::UUID);

CREATE POLICY tenant_isolation ON failed_tasks
    AS PERMISSIVE FOR ALL TO cloudclaw_app
    USING (tenant_id = current_setting('app.tenant_id', true)::UUID)
    WITH CHECK (tenant_id = current_setting('app.tenant_id', true)::UUID);

-- 授权
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO cloudclaw_app;
ALTER DEFAULT PRIVILEGES IN SCHEMA public
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO cloudclaw_app;
