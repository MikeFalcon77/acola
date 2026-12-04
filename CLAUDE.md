@AGENTS.md

# Claude Code

- Workflow simplify step: `/simplify`. Review step: `/code-review medium --max-findings 32` on the diff, repeated with fixes until it reports no new real findings (at most 5 rounds, then ask the maintainer whether to continue; rejected findings with a recorded reason don't count again).
- Start each larger change in a fresh session, or `/compact` between changes.

## Subagent models

- For mechanical work (searching code, reading files, collecting facts, read-only commands, running tests/builds and reporting, find-and-replace edits), set the Agent tool's `model` to `sonnet`. A fork always runs on the session's model, so don't fork for mechanical work.
- Review agents (`/simplify`, `/code-review`) run on the session's model.
