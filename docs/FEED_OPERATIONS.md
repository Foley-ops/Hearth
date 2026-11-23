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


## Publishing from GitHub

Two workflows can run the watcher and publishing for you, so no maintainer machine has to stay on. Every step above can still be done by hand.

| Workflow | When it runs | What it does | Secret |
|---|---|---|---|
| `.github/workflows/feed-watch.yml` | Every twelve hours (`17 */12 * * *`; the owner chose this over six on 2026-11-23), or by hand | Job `watch` (read-only token) runs `hearth-feedwatch --feeds feeds` and keeps the page snapshots and the log as a 30-day run artifact. Job `propose` (write token; no watcher, no build cache) opens one pull request per new proposal, on a branch named `feed-watch/<program>-<hash>`. A page that could not be read shows as a warning on the run. | none |
| `.github/workflows/feed-publish.yml` | On a push to `main` that changes `feeds/published/**` or `feeds/public.key`, or by hand from `main` | Refuses the development key. Skips with a notice while `feeds/published/` is empty. Otherwise it builds `hearth-cli` with no cache, signs every `feeds/published/*.json` with `HEARTH_FEED_SK`, checks each signature against `feeds/public.key`, and deploys the feeds, their `.sig` files and `public.key` to GitHub Pages | `HEARTH_FEED_SK` |

The hash in the watcher's branch name comes from the program, window and dates, so the same change gets one pull request and later runs skip it. Delete the branch to have it proposed again. If a pull request cannot be opened, the watcher removes the branch so the next run tries again. Page text in a pull request is shown as plain text in a code block; never follow a link in it, and always check the official page yourself. Neither workflow ever commits a `.sig` file or a secret.

### One-time setup (a person)

1. **Key ceremony.** On a trusted machine, run `hearth-cli feed keygen --force`. Commit the new `feeds/public.key` and release a Hearth build that contains it (see "Keys"). `feed-publish` refuses to run while `feeds/public.key` is still the development key. Until the first feed is approved it only prints "no feeds yet".
2. **Signing environment.** In the repository settings under Environments, create `feed-signing` and set three things:
   - Deployment branches and tags: "Selected branches and tags", with the single rule `main`.
   - Required reviewers: the maintainers, with "Prevent self-review" on.
   - The secret `HEARTH_FEED_SK`, added here and not as a repository-wide secret.
   Every publish then waits for a second maintainer, and no other branch or workflow can read the secret.
3. **Pages.** In Settings → Pages, set the source to "GitHub Actions", and add a custom domain if you have one. The first deploy creates the `github-pages` environment.
4. **Pull requests from Actions.** In Settings → Actions → General, turn on "Allow GitHub Actions to create and approve pull requests" so `feed-watch` can open its pull requests.
5. **Point installs at the feed.** Set `feeds.url` in Hearth's default configuration to the Pages address (for example `https://<owner>.github.io/<repo>`, or your domain) and release.
6. **Keep the schedule alive.** In a public repository, GitHub turns off scheduled workflows after 60 days with no activity in the repository. Before each expected announcement, check the Actions tab and turn `feed-watch` back on if needed, or run it once by hand.

### Each change

1. A `feed-watch` pull request appears with the before and after dates and the sentences they came from.
2. Check the official page yourself (see "Reviewing a pending change").
3. Check out the branch and run `hearth-cli feed approve <id> --by "Your Name"`. Then run `git add -A feeds/published feeds/pending`. That stages the new published feed, the record in `feeds/pending/approved/` and the removal of the pending file. Commit and push.
4. Merge. `feed-publish` waits for a maintainer's approval in the `feed-signing` environment, then signs, verifies and deploys.
5. Within a day, installs show the new dates with the new "last checked" time.

Pull requests that `GITHUB_TOKEN` opens do not start other workflows, so CI does not run on a `feed-watch` pull request until someone pushes the approval to it. That is expected: the approval commit is the one CI checks.

### Rotating the key with these workflows

`feed-publish` signs with `HEARTH_FEED_SK` and checks the result against the `feeds/public.key` on `main`, so the two must always change together:

1. Make the new pair (`hearth-cli feed keygen --force` on a trusted machine). Release a Hearth build containing the new `public.key` from a tag or release branch, **without** committing the new key to `main`. `main` keeps signing with the old pair while installs update.
2. When most installs have the new build, in one change, replace `HEARTH_FEED_SK` in the `feed-signing` environment and commit the new `feeds/public.key` to `main`. The publish this triggers signs and verifies with the new pair.

## What installs do when something goes wrong

An unreachable host, a missing or bad signature, a malformed file, or an older version: the install keeps its last verified windows, records the error, and the Compliance page says "Last check failed: …" under "Where this comes from", with the time it last checked.

## Where households see the check date

An install moves a window's "last checked" time forward only after it downloads and verifies a feed. That time shows in three places. The Compliance page has always shown it; the other two are new in v0.7:

- the Compliance page, under "Where this comes from";
- (since v0.7) the Compliance page's **Ask (AI)** answers (compliance Q&A, only when the guardian turned it on). Program dates reach the model only as the feed gave them, and when an answer cites a program window its citation line says "program dates from the signed program feed, last checked *date*";
- (since v0.7) connected AI apps that call `hearth_get_compliance`, which returns each window with its sources, `feedVersion` and `lastCheckedAt`.

So a feed that stops being published, or a host that is down, shows up as an old date in all three. The watcher, review, signing and publishing steps above have not changed since v0.6.
