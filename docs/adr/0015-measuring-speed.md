# 0015: Measuring a model's speed

Superseded by ADR 0021, which measures with chat replies, tries the helper too, and keeps
the results.

## Decision

A model's settings panel in My models has Measure speed. It loads the model once on the
graphics card (when this computer has one the runtime can use) and once on the processor
only, and in each asks the runtime for the same work: read a fixed prompt of about 500
tokens and write 128 tokens. The result is two numbers per way it ran, how fast it reads
and how fast it writes, in tokens per second, shown as measured.

When running on the processor writes at least 15% faster than on the graphics card, the
panel offers "Run on processor only" for this model; when the card is faster and the model
is set to processor only, it offers "Automatic". One click sets the model's own setting
(the per-model settings already stored, schema 6). Nothing changes on its own.

The work goes through the runtime the chat uses, one model at a time, as every load does
(ADR 0002):

- It starts only when no reply is being written, in a chat or for the local API. It stops
  the loaded model first.
- While it runs, sending a message or an API request is refused with the reason, typing
  does not load the chat's model, and the idle timer does not stop it.
- Stop cancels the load or the request in flight and stops the runtime. Deleting the
  model, moving the data folder or closing the app stops it the same way.
- When it ends, however it ends, the runtime is stopped. The next message loads the model
  with its settings, which may just have changed.

The request is `POST /completion` on the runtime's own endpoint with its key, the text
of the prompt (not the chat template, so every model gets the same work), `n_predict`
128, `ignore_eos`, `cache_prompt` off and temperature 0. A short request first warms the
runtime up; its numbers are not used. The speeds are the runtime's own `timings`
(`prompt_per_second`, `predicted_per_second`), not measured by the app around the network.

Results are kept until the app closes. The speed My models shows from chats (the average
of the last replies) stays as it is: that is what the model does on the user's own
conversations.

The context for the measurement is 4,096 tokens, or the model's own maximum when smaller:
enough for the prompt and the reply on any model, and small enough to load on the
processor alone where the planned context would not.

## Rejected

- Tuning on its own, at first load or in the background. It takes the computer's memory
  and processor for a minute without being asked, and the owner's budget forbids work
  nobody started.
- Trying many layer splits and thread counts. llama.cpp's planner already chooses the
  layers for the memory there is (ADR 0004); sweeping them costs a load each and the
  difference on the same device is small next to processor versus card, which is where
  integrated graphics often lose.
- `llama-bench.exe`. It ships in the runtime packages, but it loads the model a third time
  with its own options, so what it measures is not what the chat runs, and its output is a
  table to parse.
- Storing results in the database. They change with drivers, power plans and what else
  runs; a stale number shown as measured is worse than none.

## Failure modes

- A way that fails to load (out of memory, a driver error) is reported for that way with
  the runtime's reason; the other way is still measured.
- When the card was asked for and the runtime fell back to the processor (ADR 0009), the
  result says so instead of showing processor numbers as the card's.
- The runtime's answer is read with the same size cap as other JSON from it (16 MB). A
  missing or non-numeric `timings` field is reported as a failed measurement.
- A stalled request ends after the runtime's idle timeout (60 s without a byte).

## Threat model

No new process, port, file or network access: the same runtime, started the same way, on
its key-protected loopback endpoint. The prompt is fixed text in the binary. Nothing of
the measurement is logged except the error class of a failure.
