# 0028. Starred replies

Accepted, 2026-12-29. Adds a schema to ADR 0006.

## The problem

A reply worth keeping, such as a command that worked or a recipe, is found again only by
remembering words from it. Pinning a chat (schema 14) keeps the chat at hand, not the place in
it.

## Decision

Every reply has a star under it, except while it is being written. The starred replies of all chats are a filter of Search
chats: a star in the search field shows them in place of the chat list, the last starred first,
and words typed in the field narrow them down. Choosing one opens its chat at that reply. The star
in the field is there only once a reply is starred.

`messages.starred_at` holds when a reply was starred, NULL when it is not. A partial index on it
keeps the list cheap whatever the number of messages. Only replies are starred: the question is
right above its reply.

The words are looked for in the reply, through the full-text index of schema 7, and in the title
of its chat. At most 200 replies are listed; when there are more, the list says so, and words
find the rest.

### Replies in another version of a chat

Answering again or rewriting a message sets the later messages aside as a branch (ADR 0006,
schema 9). Search chats leaves those out. A starred reply is different: the user asked to keep
it, so it stays in the list wherever it is, under the title of the chat it belongs to.

Opening it brings its branch back, as the arrows under a message do, and nothing is lost: the
messages it replaces become a branch in turn. A branch may lie inside another one, so the app
switches from the outermost to the one that holds the reply, in one transaction.

While a reply is being written in that chat its messages must not move. The chat then opens as it
is and says why.

## Rejected

- A page of its own in the navigation. It has at most five places, and this is a way to look
  through chats, which is what the search is for.
- A table of starred messages. It would need its own cleaning on delete and a join on every
  read, to hold one value per message.
- A flag without a time. The list needs an order, and the order of writing puts a reply starred
  today under one from last month.
- Copying the text, so that the star outlives its chat. Deleting a chat promises to delete what
  was said in it.

## Failure modes

- The star cannot be saved: it goes back to what it was, and the chat says so.
- The chat is deleted: its stars go with it, and its replies leave the list.
- The reply is gone when it is chosen: its chat opens as it is, and the list is read again.
- A version of the app without this schema does not open the database and says so (ADR 0006).

## Threat model

No new input and no new reader. The words typed go into the index query quoted, as in Search
chats, and into the title comparison in Rust. The list shows the start of a reply as plain text,
so nothing in it acts. Nothing is logged.
