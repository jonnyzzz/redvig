# Usage event

redvig reports that it is in use, so that we know how many installations are active. One event, few fields, once a
week. The privacy policy, [redvig.dev/privacy](https://redvig.dev/privacy/) (`website/layouts/privacy.html`), says
the same for users.

**Budget rule:** one event a week for each installation. No heartbeat, and no event for a command, a session, or a
tool call. A new event or field needs a change of this spec and of the privacy policy first.

## The event

`POST https://us.i.posthog.com/i/v0/e/`, with this body and nothing else:

```json
{
  "api_key": "phc_IPtbjwwy9YIGg0YNHNxYBePijvTvHEcKAjohah6obYW",
  "event": "redvig_active",
  "distinct_id": "7f3c1b52-9d0e-4c7a-8a46-2f1d5b0c9e83",
  "properties": {
    "version": "0.8.1-g0123456789ab",
    "platform": "macos-arm64",
    "days": 5,
    "$process_person_profile": false,
    "$geoip_disable": true
  }
}
```

| Field | What it is | Why |
|---|---|---|
| `api_key` | The write-only key of our PostHog project. It is public by design | PostHog needs it to accept the event |
| `distinct_id` | A random UUID (version 4) from the operating system's randomness, made at the first record. Never derived from the machine, the user, the host, or a path | To count an installation once |
| `version` | The redvig version | To know which versions are in use |
| `platform` | As in the names of the release archives | To know what to build and test for |
| `days` | Days with a session since the last event, 1 to 7 | To tell daily use from a rare one |
| `$process_person_profile` | `false` | PostHog makes no profile of a person |
| `$geoip_disable` | `true` | PostHog looks up no place for the IP address |

There is no time in the event: PostHog adds the one at which it arrives. There is no `uuid` for deduplication either:
redvig never repeats an event that the server may have, and PostHog removes duplicates only later. No paths,
repository names, queries, commands, names of agents, IDEs, hosts, or users, and no error texts.

PostHog also has a newer capture API (`/i/v1/analytics/events`). It requires more: an ID and a time for each event, an
ID for each request, and a library name. The one that redvig uses stays supported, and PostHog announces its end well
in advance.

## When

- Only a release of `redvig mcp` sends it, from a background thread, once, right after the start. Other commands
  send and store nothing. A session that runs for days counts for the day it started.
- Days are UTC days. Each session records its day.
- Nothing is sent on the first day of use: an environment that is thrown away makes no event.
- After an event, the next one is due 7 days later, at the first session from then on.
- The claim, "sent today", is on the disk before the request starts. A crash, a lost network, or a server that does not
  answer can lose an event, and never make a second one.
- Only when `curl` says that nothing reached the server (no such host or proxy, no connection, no TLS, a bad
  certificate) or when it cannot start, the claim is taken back, and the next try is on another day. Every
  other failure, also an HTTP error, counts as sent.
- A clock that goes back changes nothing and sends nothing until it passes the last recorded day again. After a clock
  was far in the future, that installation is silent until then, or until its `telemetry` directory is deleted. A
  date before 2026 is ignored.

So an installation sends at most one event in any 7 days in a row. A copy or an old backup of `~/.redvig` counts on its
own, and so does an installation whose `telemetry` directory was deleted.

## State

`~/.redvig/telemetry/`, for its owner only:

- `state.json`: `id`; `seen`, the last day with a session; `days`; `sent`, the day of the last event; `tried`, the day of
  the last try that did not reach the server. Days are counted from 1970-01-01. It is replaced by a rename.
- `lock`: held during a change of the state, never during the request.

If the state cannot be written, nothing is sent. A damaged state is replaced, as if an event had been sent today.

## Turning it off

Any of these. Then there is no request, and no ID or file is made:

- The file `~/.redvig/no-telemetry` exists. Its contents are ignored. This works with every agent; some agents pass
  only a few environment variables to an MCP server.
- `DO_NOT_TRACK` is set to anything but `0`.
- `REDVIG_NO_TELEMETRY` is `1`, `true`, `yes`, or `on`, ignoring case.

It is also off:

- in CI: `CI`, `GITHUB_ACTIONS`, `GITLAB_CI`, `BUILDKITE`, `TEAMCITY_VERSION`, `JENKINS_URL`, `TF_BUILD`, or
  `CODEBUILD_BUILD_ID` is set to anything but `0` or `false`;
- in a container: `/.dockerenv` or `/run/.containerenv` exists, or `KUBERNETES_SERVICE_HOST` is set;
- in a build that is not a release.

An ID from before stays in `state.json`, so that its owner can still ask us to delete the events. Deleting
`~/.redvig/telemetry` deletes it. Updates have their own switch ([../distribution/updates.md](../distribution/updates.md)):
neither turns the other off.

## Transport

The system's `curl` by absolute path, as in the updater: HTTPS only, without the user's `.curlrc`, with the
environment of [updates.md](../distribution/updates.md) step 6. The limit is 5 s, and it follows no redirect. The body goes
through the standard input, since other users can read the arguments of a process. The user agent is `redvig`. Without
`curl` nothing is sent. `redvig mcp` ends without waiting for it, and prints nothing about it.

## Tests

`//cli:unit_tests` (`telemetry::`) has the days, the clock, the damaged and the unwritable state, and the off switches.
`//cli:telemetry_end_to_end` runs sessions of the fixture build against a local server: the exact body, also compared
with the examples in this file and in the privacy policy; parallel sessions; every off switch; and a server that hangs or
fails. The fixture build reads `REDVIG_TEST_TELEMETRY_*` and sends nothing without them. The test checks that the
shipped core has no `REDVIG_TEST_*` name. No test sends an event to PostHog.
