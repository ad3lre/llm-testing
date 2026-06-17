-- Chat session metadata on calls (mode = text_chat).

ALTER TABLE calls ADD COLUMN IF NOT EXISTS title TEXT;
ALTER TABLE calls ADD COLUMN IF NOT EXISTS model TEXT;
ALTER TABLE calls ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

CREATE INDEX IF NOT EXISTS idx_calls_text_chat ON calls (updated_at DESC) WHERE mode = 'text_chat';
