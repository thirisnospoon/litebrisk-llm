# 0023: What stays of a chat that no longer fits

Accepted, 2026-12-23.

## Decision

A chat longer than the model's context is trimmed: the oldest messages are no longer sent
(ADR 0002). From then on the model did not know the user's name, the decision made an hour
ago or the rule it was given in the third message. Small models run with short contexts and
lose the beginning first.

Now the user's own messages from the trimmed part go along, after the instructions, in the
system message. The replies do not. What the user said is where the facts and the rules are,
and it is a small part of the text.

- They take at most a tenth of the context: four bytes a token at first, and less when the
  model's own count says they take more, as digits do. When they do not fit, the longest are
  cut first, to one length for all; if that length would be under 80 bytes, the oldest go.
- They are put together from the messages at every send and stored nowhere. The same start of
  the chat gives the same text, so the runtime keeps reusing what it read.
- If the newest message fits the context only without them, it is sent without them.
- The line in the chat that marks where the model's view starts says which of the two it was.
- A remote server does not say how long its context is, so a chat that was trimmed and then
  moved to one gets the tenth of 4,096 tokens.

## Measured

Two chats, one in Russian and one in English, trimmed after five questions; six questions
about facts from the trimmed part, asked four times each. Qwen3 0.6B Q8_0, right answers:

| The model is sent | Right of 48 |
|---|---|
| Only the messages that fit | 1 |
| Notes the model wrote before the trim | 16 |
| The user's messages | 47 |
| The whole chat, untrimmed | 42 |

The user's messages here were one or two sentences each. Long pasted text is cut and keeps
less.

## Rejected

- Notes the model writes itself when the chat is trimmed. Built and measured first: the 0.6B
  model lost facts, changed a date, and in English often repeated the request back. It also
  takes time, and a model that always thinks spends it on thinking.
- Searching the old messages for ones that match the question. It needs an embedding model
  and its memory, and misses what the question does not mention, such as a standing rule.
- Keeping the replies too, shortened. They are many times longer than the questions, so
  everything would be cut to a few words.

## Threats

The text is the user's, already part of the chat, and goes to the same model as before.
Quoted in the system message it may weigh more than it did as a message; text the user
pasted from elsewhere gets that weight too. The app gives the model no tools in a chat, so
such text can change only what the model says.
