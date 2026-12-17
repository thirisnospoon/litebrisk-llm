# 0021: Finding the fastest settings

Accepted, 2026-12-17. Replaces the measuring part of ADR 0015.

## Decision

Measure speed (ADR 0015) becomes Find the fastest settings. It answers one question for
one model on this computer: which way of running it writes fastest. It runs only when the
user presses it, shows each step as it goes, and can be stopped at any point.

The ways it tries, each loaded once, in this order:

1. On the graphics card, when the runtime has one (the default).
2. On the processor only.
3. On whichever of those wrote faster, with the helper (ADR 0020), when the model has one,
   even if the user turned it off for that model.
4. The way the model runs with its own settings now, if it was not among those, so that
   the result can be compared with it.

Each way gets the same three chat requests through the runtime's
`/v1/chat/completions`, with the model's chat template, thinking off where the template
allows it, temperature 0.7 and a fixed seed: write a Python function, explain a concept,
write a short story. Each reply is at most 128 tokens; the writing speed is all tokens written over the time
spent writing them. Reading is timed apart, on ADR 0015's fixed prose of about 500 tokens
without a chat template, and the time to the first word is that reading plus the first
token. Real chat requests for writing, not ADR 0015's repeated
prose, because a helper guesses repeated text far better than a reply, and the helper is
one of the ways compared. A short request first warms the runtime up and is not counted.

For each way the panel shows, from the runtime's own `timings` and its log:

- writing speed, in tokens per second;
- reading speed, in tokens per second;
- time to the first word after a 500-token message, in seconds, without the load;
- memory, as measured while it loaded (the same figures as the memory bar);
- with the helper, the share of its guesses the model kept.

The context is the one the model is planned for (ADR 0009), capped at 8,192 tokens so
that a run stays short; the panel says which. A way that fails to load says why and the
others still run.

When the fastest way writes at least 10% faster than the model's current settings, the
panel offers one button that sets the model's own settings to it (Run on, Helper model;
schema 6 and 12). Nothing changes on its own.

Results are kept in the database (schema 13): `speed_runs` holds the model, the runtime
folder name (the llama.cpp build and backend, such as `b12977-vulkan`), the context and
the time; `speed_trials` holds each way's figures. Ways that failed are shown with their
reason but not kept. The panel shows the
latest run and, under it, earlier runs of the same model as a short list with their date
and build, so a new llama.cpp or driver can be compared with the last one. At most 20
runs are kept per model, the oldest going first; a model's runs are deleted with it.
ADR 0015 rejected storing results because a stale number shown as measured is worse than
none; every stored run is shown with its date and build, never as the current speed.

The runtime is used as in ADR 0015: one model at a time, not while a reply is written,
replies and API requests refused with the reason while it runs, and the runtime stopped
when it ends, however it ends.

A run of three ways on Qwen3 14B here takes about four minutes: three loads of about
20 seconds and nine replies of 128 tokens at 6 to 10 tokens a second.

## Rejected

- Trying more settings: KV cache types for the model itself, thread counts, batch sizes,
  flash attention. Each costs a load, the differences on one device are small next to
  card versus processor, and a quantized cache for the model can change its answers.
- Tuning without being asked, at first load or in the background. Same reason as
  ADR 0015: minutes of the computer's memory and processor that nobody started.
- `llama-bench.exe`: it does not run the helper or the chat template, so it measures
  something the chat does not do.
- Longer replies. 128 tokens settle within a few percent here (runs of 300 tokens gave
  the same order), and every extra token is waiting time times nine.

## Failure modes

- A way runs out of memory or the driver fails: that way shows the runtime's reason; the
  others run.
- The runtime falls back to the processor when the card was asked for (ADR 0009): the
  result says so and is not shown as the card's.
- Stopped, the model deleted, the data folder moved or the app closed during a run: the
  run ends, the runtime is stopped, and nothing partial is stored.
- A database write fails: the result is still shown, and the panel says it was not kept.

## Threat model

No new process, port, file or network access: the runtime started the same way, on its
key-protected loopback endpoint, with fixed prompts from the binary. Stored runs hold
numbers, a build name and a backend name, never prompts or replies. Nothing of a run is
logged except the error class of a failure.
