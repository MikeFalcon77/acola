# rbuild — project reference

Documents that span every change, kept outside `openspec/changes/`. They are not
specs: requirements are stated in the changes' specs (in `openspec/specs/` once archived), and each
change's decisions are in its `design.md`.

| File | What it is | Source of truth for |
|---|---|---|
| `requirements.md` | the project requirements: purpose, the requirements R1–R19 with the specs that state them, and the comparison with existing projects | the overview of requirements and the comparison |
| `execution-plan.md` | the order of work across changes: steps, what each needs, gates, checks along the way, how a step runs | the order, and what each step waits for |

## Rules

- A requirement is written once, in a spec; `requirements.md` names the spec. A decision is
  written once, in its change's `design.md`.
- A change that adds or drops a requirement updates `requirements.md` in the same commit.
- A change's proposal names its steps in `execution-plan.md`, and a commit that changes a step
  changes its row too.
