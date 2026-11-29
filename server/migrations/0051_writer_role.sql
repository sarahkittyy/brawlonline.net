-- A 'writer' role: the blog editor (/blog/write/, /v1/blog/...) and nothing else. Admins keep
-- everything they had (the blog too, the launcher's admin tools, /v1/admin/...); a writer is a
-- player everywhere but the blog (Sarah's board, 2026-11-29: "can we give PROB#922 access to the
-- blog editor? (without admin for everything else)"). Set with `pp-admin user role IDENT writer`.

ALTER TABLE users DROP CONSTRAINT users_role_check;
ALTER TABLE users ADD CONSTRAINT users_role_check CHECK (role IN ('user', 'writer', 'admin'));
