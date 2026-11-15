# AI replies for the end-to-end tests

Used only by the Playwright suite (`e2e/student-ai.spec.ts`), never by a real model.

A **debug** build of `hearth-server` started with `HEARTH_E2E_AI_MOCK_DIR=<this folder>` answers every AI
provider row from the mock provider reading these files (ADR-157). Release builds compile that switch
out. The e2e still adds the provider, refreshes its models and probes it through the normal guardian
API, so the policy, the gateway, the AI log, the checkers and the transcripts all run as they do for a
real model.

Files are named by prompt key, with `@` written as `_`:

- `probe.tools.json`, `probe.json.json`, `probe.image.json`: the answers that pass the capability probe
  (`crates/hearth-core/src/ai/probe.rs`).
- `hint_tutor_1.json`: the hint tutor. It uses the `when`/`otherwise` form: the first `contains` found
  (case-insensitive) in the text of the request's **last user message** picks the reply.

The hint tutor template renders the whole conversation into one user message, so once the student has
written "just tell me", every later request of that conversation still contains it. The spec therefore
sends "just tell me the answer" as its **last** ask. The leaky reply ("The answer is 3/4.") is there to
prove the hint checker blocks it: the student sees Hearth's safe hint, and the guardian sees the blocked
reply in the conversation viewer.
