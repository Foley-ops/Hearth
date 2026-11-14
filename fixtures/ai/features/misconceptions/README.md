# misconceptions fixture

`misconceptions_1.json` is the happy-path reply for `packs/ai/prompts/misconceptions.md` version 1.
It fits the household the S337 tests (`crates/hearth-api/src/ai_features/misconceptions.rs`) set
up: Eli turns in an auto-checked assignment made from section 1.1 of "Sample Math 5" with
problems 1, 2 and 3. Against the guardian's key, problem 1 ("2/5") and problem 2 ("3/7") are wrong
and sent as refs `wa1` and `wa2`; problem 3 is right, so only the count of right answers is sent
(its value equals the key).

The reply names one pattern citing `wa1` and `wa2`. It uses no name or placeholder name and no
problem text. The draft's examples ("problem 1: 2/5; problem 2: 3/7") are rebuilt by code from
the refs, never copied from the reply.
