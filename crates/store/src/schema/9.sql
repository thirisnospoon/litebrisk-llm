-- Branches of a conversation (docs/adr/0006-database.md, schema 9). Answering again or
-- rewriting a message keeps the messages it replaces as a branch: a chat row that is not
-- listed, holding them under the same `seq`s, `branch_at` the first of them. A branch of
-- a branch hangs off the branch it was made in.
ALTER TABLE chats ADD COLUMN branch_of INTEGER REFERENCES chats (id) ON DELETE CASCADE;
ALTER TABLE chats ADD COLUMN branch_at INTEGER CHECK (branch_at >= 0);

CREATE INDEX chats_branches ON chats (branch_of, branch_at) WHERE branch_of IS NOT NULL;
