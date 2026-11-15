# Program feed operations

Hearth shows time-bound program dates (for example the Texas Education Freedom Account application window) only from a **signed program feed**. This guide is for the maintainers who run that feed. Installs never run any of this; they only download and verify the published files.

```
official pages ──► hearth-feedwatch ──► feeds/pending/*.json ──► review ──► hearth-cli feed approve
                                                                             │
installs ◄── static hosting ◄── feeds/published/<jurisdiction>.json + .sig ◄─┘ hearth-cli feed sign
```

## Layout

| Path | What it is | In git? |
|---|---|---|
| `feeds/sources/*.yaml` | What to watch: program id, jurisdiction, cycle hint, source URLs and their date patterns (PROJECT §B9) | yes |
| `feeds/snapshots/<program>/` | Each run's copy of every fetched page, for checking what a page said and when | no |
| `feeds/pending/<program>-<timestamp>.json` | Proposed changes: before, after, and the sentences the dates came from | no |
| `feeds/pending/approved/` | Proposals after approval, kept for the record | no |
| `feeds/published/<jurisdiction>.json` (+ `.sig`) | What installs download | yes, plus the hosted copy |
| `feeds/public.key` | The public half of the signing key; compiled into Hearth | yes |
| `HEARTH_FEED_SK` | The secret half. **Never** in a file in the repository | no |

## Running the watcher on a schedule

`hearth-feedwatch --feeds feeds` does one run: each source is fetched once (20 s timeout, identifying user agent), saved under `snapshots/`, searched with its patterns, and compared with the published record. A difference becomes one file in `pending/`. Silence on a page is never treated as a change.

Run it every six hours (the `schedule` in each source file), for example with cron:

```
0 */6 * * * cd /srv/hearth && ./hearth-feedwatch --feeds feeds >> feeds/watch.log 2>&1
```

or a systemd timer with `OnCalendar=*-*-* 00/6:00:00`. A failing source is logged and the others still run.

## Reviewing a pending change

1. Open the pending file. `before` and `after` show the dates; `evidence` lists every sentence the dates came from and which page it was on.
2. Open the **official page** yourself and confirm the dates, times and time zone. Official pages sometimes disagree with each other (in the 2026 TEFA cycle two Comptroller pages showed different close dates for a while). When they disagree, wait, or contact the agency, before approving.
3. If the proposal is wrong (a pattern matched the wrong sentence), delete the pending file and fix the pattern in `feeds/sources/`.

## Approving, signing and publishing

```
hearth-cli feed approve us-tx-tefa-20270320T140000Z --by "Your Name"
HEARTH_FEED_SK=… hearth-cli feed sign US-TX
hearth-cli feed verify feeds/published/us-tx.json
```

`approve` writes the official dates into the window, adds a history line ("… (approved by Your Name)"), and bumps the feed version (`YYYY.M.D.N`). Installs refuse any feed older than the one they have. `sign` signs the exact bytes and checks the result against `public.key`.

Then copy `feeds/published/` to the static host (any HTTPS host that serves files as-is: object storage, a static site host, a plain web server). Installs read `<feeds.url>/<jurisdiction>.json` and `.sig`, by default once a day and at start-up, and on "Check sources now".

## Before a cycle is announced

```
hearth-cli feed project us-tx/tefa --cycle 2027-28 --jurisdiction US-TX
```

This creates a `projected` window from the previous cycle: the same months one year later, labeled as an estimate (for example "early February 2027"), with its basis ("2026-27 window opened 2026-02-04"). Sign and publish it as usual. Installs show it dashed and labeled "Projected (estimate)". When official dates are approved they replace the projection, and calendar events households added move by themselves.

## Keys

- Create the pair once: `hearth-cli feed keygen`. It writes `feeds/public.key` and prints the secret **once**. Store the secret in a password manager or secrets store as `HEARTH_FEED_SK`. Commit `public.key`; release a Hearth build containing it.
- A test (`repository_has_no_committed_secrets`) fails if any tracked file is a `*.sk` file or contains a feed secret key or a private-key block.
- **Rotating:** generate a new pair with `hearth-cli feed keygen --force`, release a Hearth version with the new `public.key`, keep signing with the old key until most installs have updated, then switch. An install with the old build cannot verify feeds signed with the new key and keeps its last good state, showing when it last checked.
- **If the secret leaks:** rotate immediately, and note in the release that feeds signed before the rotation should be re-verified.

## What installs do when something goes wrong

An unreachable host, a missing or bad signature, a malformed file, or an older version: the install keeps its last verified windows, records the error, and the Compliance page says "Last check failed: …" under "Where this comes from", with the time it last checked.

## Where households see the check date

An install moves a window's "last checked" time forward only after it downloads and verifies a feed. That time shows in three places. The Compliance page has always shown it; the other two are new in v0.7:

- the Compliance page, under "Where this comes from";
- (since v0.7) the Compliance page's **Ask (AI)** answers (compliance Q&A, only when the guardian turned it on). Program dates reach the model only as the feed gave them, and when an answer cites a program window its citation line says "program dates from the signed program feed, last checked *date*";
- (since v0.7) connected AI apps that call `hearth_get_compliance`, which returns each window with its sources, `feedVersion` and `lastCheckedAt`.

So a feed that stops being published, or a host that is down, shows up as an old date in all three. The watcher, review, signing and publishing steps above have not changed since v0.6.
