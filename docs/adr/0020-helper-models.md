# 0020: Helper models

Accepted, 2026-12-14.

## Decision

A large model writes one token per pass over all its weights, so on a home computer its
writing speed is set by memory bandwidth, not by arithmetic. A small model with the same
tokenizer can guess the next few tokens cheaply, and the large one checks several guesses
in one pass, keeping the ones it would have written itself. The answer is the large
model's own: a guess it would not have written is thrown away and replaced by its own
token, so only the speed changes. llama.cpp calls this speculative decoding with a draft
model; the app calls the small model a helper.

The app picks the helper itself from the models already in My models:

- Same tokenizer, read from each file's header when it is added: `tokenizer.ggml.model`,
  `tokenizer.ggml.pre`, the number of tokens and merges, and the begin and end token ids,
  all equal.
  llama.cpp refuses a draft model whose vocabulary differs; this catches it before a load.
- At most a fifth of the large model's file size. A helper costs a pass of its own per
  guess; a larger one guesses better but its cost eats the gain.
- Not a model that reads images, and no helper for one: the pinned runtime has not been
  tested with a projector and a draft model together (as with saved readings, ADR 0019).
- The smallest that qualifies; the lower id on a tie, so the choice is stable.

Memory is planned with the helper, never at the large model's expense:

- After the large model's context is planned (ADR 0009), the planner is asked what the
  helper needs at that same context. llama-server gives the draft model a KV cache as long
  as the large model's: Qwen3 0.6B takes 896 MiB of it at 8,192 tokens in f16, more than
  its weights. The helper's cache is q8_0 (`--spec-draft-type-k/v q8_0`, and `-ctk/-ctv
  q8_0` for the planner), which halves it (476 MiB) and guessed as well in the tests here
  (63 of 66 guesses kept either way); the large model's own cache is unchanged. With
  Qwen3 14B at 32K tokens, the helper adds 3.0 GB to the plan instead of 4.6 GB.
- If both fit the memory limit, and on a graphics card with its own memory what goes on
  the card fits the card, the estimate the memory bar shows includes the helper, and
  the settings panel says how much it adds. If not, the model runs alone at the context it
  planned. The context is never shortened to make room for a helper.

The runtime starts with `--spec-type draft-simple --spec-draft-model <helper path>`. The helper follows
the large model's devices: on the processor when the model runs on the processor only.
If the runtime fails to start with a helper, it is started again without one, the panel
says the helper could not be loaded, and that model is not tried with it again until the
app restarts: each try loads the large model a second time. The load time limit counts
the helper's file with the model's.

Each model's settings in My models have Helper model: Automatic (the default) or Off,
stored with the model's other settings (schema 12). Off is for when a helper makes a model
slower on some computer, or its memory is wanted for a longer chat elsewhere.

When the large model has Qwen3's tokenizer and no helper is downloaded, the panel offers the built-in
Qwen3 0.6B (610 MB) with one line on what it does. Nothing is downloaded unasked.

Saved readings (ADR 0019) hold the large model's cache only. After a restore the helper
still guessed well here: Qwen3 0.6B on a 3,115-token conversation kept 149 of 149 guesses
after a restore and 148 of 152 without one.

Deleting a model that is loaded as a helper stops the runtime, as deleting the loaded model
does, so the file is not in use when it goes. Find the fastest settings (ADR 0021) times
the model with and without its helper on chat replies, so whether the helper pays off on
this computer is measured, not assumed.

Measured on the reference PC (Radeon 680M, shared memory), Qwen3 14B Q4_K_M with Qwen3
0.6B Q8_0, 8,192 tokens of context, 300-token replies, writing speed in tokens per second,
the mean of a run at temperature 0 and one at 0.7:

| Reply | Alone | Helper | Helper, `--spec-draft-p-min 0.6` |
|---|---|---|---|
| Python function | 6.3 | 9.4 | 9.3 |
| Explanation | 6.4 | 7.5 | 7.8 |
| Answer in Russian | 6.2 | 6.8 | 7.3 |
| Short story | 6.4 | 6.1 | 6.7 |

Runs differ by about 5%. Without a floor the helper keeps guessing when it is unsure, and
on prose two of three guesses are thrown away, which costs more than it saves; with
`--spec-draft-p-min 0.6` it stops a run of guesses at the first token it gives less than
0.6, and no reply was slower than without it. Up to 6 guesses a run instead of 3 did not
help. So the runtime starts with that floor, and Automatic stays the default.

## Rejected

- Picking a helper by name or family. Names are free text; the tokenizer in the header is
  what llama.cpp compares. The Qwen3 download offer compares the large model's tokenizer
  with the one Qwen3 0.6B is known to have.
- N-gram speculation (`ngram-mod` and the like), which needs no second model. It guesses
  from text already in the context, so it helps when a reply repeats its input (editing
  code) and does little for new prose. It may come later as its own choice, measured on
  its own.
- Shortening the context to fit a helper. A longer memory of the conversation matters more
  than faster writing, and the user chose the context.
- A helper for remote models. The remote server decides how it runs.
- Measuring the helper on ADR 0015's fixed prompt, prose repeated five times: a helper
  guesses repeated text far better than a real reply, so the number would overstate the
  gain. ADR 0021 measures it on chat replies instead.

## Failure modes

- The header fields are missing (an old or odd file): the model has no fingerprint and is
  never paired, as a helper or with one.
- Two tokenizers that match on these fields but differ inside: llama.cpp refuses at load,
  and the restart without a helper covers it.
- The helper's file is gone or unreadable when the model loads: the start fails and the
  retry without a helper answers.
- A helper that guesses badly (another domain, another language) slows writing a little;
  the guesses are still checked, so the answer is unchanged. Off in the panel stops it.
- Memory: a helper that fits the plan but not the moment (another program grew) fails the
  load like any model; the retry without it uses less.

## Threat model

No new input crosses a boundary. The fingerprint comes from headers the app already reads
with bounds (ADR 0004); its strings are capped at 64 characters before they are stored.
The helper's path is one of the app's own model records, passed as an argument, never
text from a model or a web page.
