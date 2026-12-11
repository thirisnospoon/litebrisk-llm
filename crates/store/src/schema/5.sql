-- The model that wrote a reply, for the speed measured on this computer
-- (docs/adr/0006-database.md).
ALTER TABLE messages ADD COLUMN model_id INTEGER REFERENCES models (id) ON DELETE SET NULL;

-- The first message of a chat the model is sent, once older ones no longer fit its context.
ALTER TABLE chats ADD COLUMN context_from INTEGER;
