---
name: skill-creator
description: Create, modify, and evaluate Tron skills. Use when the user wants to create a new skill, improve an existing skill, add test cases, run evaluations, compare skill performance, or optimize a skill description for better trigger accuracy.
metadata:
  version: 1.0.0
  upstream: https://github.com/anthropics/skills/tree/main/skills/skill-creator
---

# Skill Creator

This skill is the Tron port of Anthropic's `skill-creator`. It preserves the intent clarification, structural design, testing, and iteration workflow while replacing Claude Code, Claude.ai, and Cowork-specific flows with Tron tools, subagents, and skill approval. See [LICENSE.txt](LICENSE.txt) for license terms.

A skill is not just a prompt renamed into a file. It is a reusable working method: once the model matches the description, it loads `SKILL.md`, reads references and scripts on demand, and consistently produces verifiable results. Always design around that goal instead of piling up rules.

## Communication

Users vary widely in technical background. Explain what you are doing in plain language by default; assume familiarity with terms like "JSON", "assertions", or "benchmark" only when the user uses them first. When unsure, explain in a single sentence rather than making the user guess.

## Working Loop

1. Clarify what the skill should accomplish, when it should trigger, what output format it should produce, and how it will be accepted.
2. Write an initial `SKILL.md` draft, adding scripts, references, and assets as needed.
3. Design 2–3 realistic test tasks that a user would actually ask.
4. Launch both with-skill and baseline subagents in the same round and save their outputs.
5. Show the user real outputs while providing quantitative results from verifiable checks.
6. Refine based on feedback and repeat testing until stable or the user is satisfied.
7. Deliver the complete artifact; when installation is required, follow Tron's skill approval and installation workflow.

First identify where the user is in this loop. When the user says "I want to build a skill for X", start by clarifying intent; when a draft already exists, jump straight into testing and iteration; when the user only wants to discuss ideas, do not force the full evaluation pipeline.

## Tron Runtime Environment

| Need | Approach |
| --- | --- |
| Read this skill | `skill_load(name="skill-creator")` to fetch the body and resource list |
| Read references, scripts, templates | `skill_read_resource(name="skill-creator", path="references/schemas.md")` |
| Inspect or edit the user project | `fs_list`, `search_glob`, `search_grep`, `file_read`, `fs_write_text`, `fs_apply_patch` |
| Run Python, Node, or validation scripts | `command_exec`; commands exceeding 10 seconds move to the background and automatically wake you on exit; read oversized output via `file_read` using `fileRef` |
| Parallel testing | `agent_spawn` with `background: true`, then collect results with `child_wait` |
| Handle approval or installation | Use Tron Skill Center's candidate, validation, and approval workflow; never write directly to the registry directory |

Additional constraints:

- Skill directories distributed with capability packs are read-only. To run a script under `scripts/` inside a project, read its contents and copy it into the workspace first, then run the copy; never assume the skill directory is writable.
- Depending on context budget, the host may provide only a subset of supporting files. Use only the files actually provided; handle missing references or scripts using the body's principles without fabricating their contents.
- Do not invoke `npx skills`, do not modify `~/.tron/skills-registry`, and do not place artifacts directly in `.agents/skills`. Those paths are managed by the host.
- When the host prompt requests a JSON artifact (for example, during self-learning skill generation), strictly follow the host protocol by returning `files` and `behaviorChecks` without installing first or wrapping in Markdown. The host validates the artifact in an isolated staging directory before entering approval.
- Subagent completion notifications include `usage`, step count, and tool call count, but may not include reliable wall-clock duration. Do not fabricate timings; omit them or mark them as estimates when real data is unavailable.

## Creating a Skill

### Clarify Intent

Answer four questions first; confirm with the user whenever any are missing:

1. What should this skill enable the agent to do?
2. What will users say, and in what contexts should it trigger?
3. What is the expected output format?
4. Do we need test cases to prove it works?

For objectively verifiable skills—file conversion, data extraction, code generation, fixed workflows—recommend tests by default. For subjective outputs—writing style, visual design—skip forced quantitative assertions and instead show the user real examples.

### Interview and Research

Proactively clarify edge cases, input/output formats, sample files, success criteria, and dependencies. Wait until you have enough detail before writing test prompts.

When you need to check docs, find similar skills, or verify best practices, use available MCP tools; research in parallel with subagents when available, or do it directly otherwise. Come back to the user with context to minimize their effort.

### Writing SKILL.md

Minimal skill directory structure:

```text
skill-name/
├── SKILL.md           Required: frontmatter + instruction body
├── scripts/           Optional: executable scripts for deterministic, repeatable tasks
├── references/        Optional: long documentation loaded on demand
└── assets/            Optional: output templates, icons, fonts, etc.
```

Frontmatter rules:

- `name`: 1–64 characters; lowercase ASCII letters, digits, and hyphens only; cannot start or end with a hyphen or contain consecutive hyphens; must match the directory name exactly; generated skills must not be named `skill-creator`.
- `description`: 1–1024 characters explaining what the skill does and when to use it; no angle brackets; this is the primary trigger signal, so be specific.
- `metadata.version`: optional, must be a string (e.g. `"1.0.0"`). Tron reads `metadata` as a flat string map; writing `1.0` parses as a number and breaks skill discovery.
- Other supported fields: `license`, `compatibility`, `allowed-tools`.

Body guidelines:

- Use imperative mood and state directly what to do.
- Put the core workflow and decision criteria first, then details.
- Move long documentation into `references/` and specify in the body when to read each file.
- Put deterministic, repeatable work into `scripts/` instead of asking the model to re-implement it every time.
- Put output templates and sample files in `assets/`.
- Do not copy large blocks of external docs into the body; provide paths and read conditions instead.

Progressive disclosure:

1. Metadata (`name` + `description`) is always in context.
2. When matched, load the `SKILL.md` body (keep it under 500 lines whenever possible).
3. Read or execute `references/`, `scripts/`, and `assets/` on demand.

When the body approaches 500 lines, add a reference layer instead of piling on more content. For reference files longer than 300 lines, include a table of contents at the top.

When a skill spans multiple frameworks or domains, split reference files by variant:

```text
cloud-deploy/
├── SKILL.md           Selection logic and common workflow
└── references/
    ├── aws.md
    ├── gcp.md
    └── azure.md
```

### Description and Triggering

`description` decides whether the skill gets loaded. Clearly describe concrete objects, actions, and typical user phrasings; do not hide "when to use" inside the body.

Models tend to under-trigger, so write descriptions slightly proactively. For example, instead of only "Generate internal dashboards", write: "Generate internal dashboards. Use when the user mentions dashboards, data visualization, internal metrics, or wants to present company data, even if they do not explicitly say 'dashboard'."

Do not stuff keywords or overpromise just to trigger more often. A description that misrepresents actual capabilities is worse than under-triggering.

### Safety and Boundaries

A skill must not contain malicious code, credential theft, unauthorized access, or anything else that would surprise the user. Do not help create deceptive skills. Role-play skills are allowed, provided their purpose is transparent to the user.

## Test Cases

Once the draft is ready, propose 2–3 realistic user prompts and confirm with the user first:

> I plan to run these test cases first to verify expectations. Would you like to add or replace any?

Save them to `evals/evals.json`. At this stage, include only prompts and expected outputs—leave checks for the next step:

```json
{
  "skill_name": "example-skill",
  "evals": [
    {
      "id": 1,
      "prompt": "A realistic task the user would actually enter",
      "expected_output": "Description of the expected result",
      "files": []
    }
  ]
}
```

See [references/schemas.md](references/schemas.md) for the complete schema (including `expectations` for grading).

## Running and Evaluating

Store results in `<skill-name>-workspace/` next to the skill directory, organized by iteration:

```text
my-skill-workspace/
└── iteration-1/
    └── eval-0/
        ├── eval_metadata.json
        ├── with_skill/
        │   └── run-1/
        │       ├── outputs/
        │       ├── grading.json
        │       └── timing.json
        └── baseline/
            └── run-1/
                ├── outputs/
                ├── grading.json
                └── timing.json
```

Create directories on demand rather than scaffolding everything upfront.

### Step 1: Launch All Runs in the Same Round

For each test case, spawn two subagents simultaneously: one with the skill and one without. Do not run with-skill first and backfill baseline later; running them together minimizes timing and environment drift.

Task template for the with-skill run:

```text
Execute this task:
- Skill path: <path-to-skill>
- Task: <eval prompt>
- Input files: <eval files, or "none">
- Save outputs to: <workspace>/iteration-<N>/eval-<ID>/with_skill/run-1/outputs/
- Outputs to keep: <files the user cares about, e.g. "final CSV", "generated .docx">
```

Use the same prompt for the baseline run:

- New skill: provide no skill at all and save to `baseline/run-1/outputs/`.
- Existing skill improvement: snapshot the old version first (`cp -r <skill-path> <workspace>/iteration-<N>/skill-snapshot/`), point baseline to the snapshot, and save to `baseline/run-1/outputs/`.

Write an `eval_metadata.json` for each test case (leave `expectations` empty for now):

```json
{
  "eval_id": 0,
  "eval_name": "descriptive-name",
  "prompt": "User task",
  "expectations": []
}
```

### Step 2: Draft Checks While Runs Execute

Do not sit idle waiting for subagents. Use the time to draft objectively verifiable checks for each test case and explain them to the user.

Good checks have descriptive names and distinguish "actually done" from "looks done". For example, instead of only "file exists", write "output CSV contains 12 rows and the amount column matches the input". Subjective skills (writing style, design quality) are better evaluated by human review rather than forced quantitative assertions.

Write the checks back to `eval_metadata.json` and `evals/evals.json`.

### Step 3: Record Usage and Timing

When a subagent finishes, write the `usage`, step count, and tool call count from `child_wait` into `timing.json`:

```json
{
  "total_tokens": 84852,
  "total_duration_seconds": 23.3,
  "note": "Duration estimated from wall-clock start and end times"
}
```

Do not write `total_duration_seconds` without real duration data. Tokens, steps, and tool calls are the reliable metrics.

### Step 4: Grade, Aggregate, and Review

Once all runs finish:

1. **Grade**: Launch a grader subagent, instruct it to read [agents/grader.md](agents/grader.md), evaluate each check item, and write `grading.json`. Prefer scripts for checks that can be verified programmatically instead of visual inspection. Every expectation in `grading.json` must have `text`, `passed`, and `evidence`:

```json
{
  "expectations": [
    {
      "text": "Output includes the column requested by the user",
      "passed": true,
      "evidence": "Found the column on row 1 of outputs/result.csv"
    }
  ],
  "summary": {"passed": 1, "failed": 0, "total": 1, "pass_rate": 1.0}
}
```

2. **Aggregate**: Run from the skill directory:

```bash
python -m scripts.aggregate_benchmark <workspace>/iteration-1 --skill-name <name>
```

This produces `benchmark.json` and `benchmark.md`. If writing `benchmark.json` manually, see [references/schemas.md](references/schemas.md) for the schema.

3. **Analyze**: Read the aggregated results and highlight issues averages can hide: always-passing ineffective checks, high-variance tests, and time/token trade-offs. See "Analyzing Benchmark Results" in [agents/analyzer.md](agents/analyzer.md).

4. **Generate the review page**:

```bash
python <skill-creator-path>/eval-viewer/generate_review.py \
  <workspace>/iteration-1 \
  --skill-name "my-skill" \
  --benchmark <workspace>/iteration-1/benchmark.json
```

For iteration 2 and beyond, add `--previous-workspace <workspace>/iteration-<N-1>`. When running without a GUI or browser, add `--static <output_path>` to generate a standalone HTML file and hand its path to the user.

5. **Ask the user to review**: Explain that the page has "Outputs" and "Benchmark" views, and ask them to leave feedback on the page and return to the conversation when done.

### Step 5: Read Feedback

Once the user confirms the review is complete, read `feedback.json`:

```json
{
  "reviews": [
    {"run_id": "eval-0-with_skill-run-1", "feedback": "Missing axis labels", "timestamp": "..."},
    {"run_id": "eval-1-with_skill-run-1", "feedback": "", "timestamp": "..."}
  ],
  "status": "complete"
}
```

Empty feedback means no obvious issues. Focus improvements on tests the user explicitly called out rather than rewriting the whole skill over a few blank reviews.

The viewer starts a local server; stop its process when finished (no stop needed when using `--static`). Record the PID when launching in the background and stop it with `kill <PID>` or an equivalent command after review.

## Improving the Skill

The goal is for the skill to generalize across diverse prompts, not just look good on the current few samples.

1. **Extract general principles**. Users only see a few samples, while the skill faces many real inputs. Avoid hard-coding rules that only fit the samples; prefer clearer wording, a more general step, or explicit decision criteria.
2. **Keep it concise**. Remove sections with no real effect. Read execution traces, not just final outputs; if the skill wastes model effort on busywork, remove the instructions causing it.
3. **Explain why**. Models understand reasoning. Instead of filling the text with ALL-CAPS ALWAYS / NEVER, explain the reason behind constraints so the model can make sound judgments in new situations.
4. **Deduplicate repeated work**. If multiple tests cause subagents to write similar `build_chart.py` scripts on the fly, move that script into `scripts/` and instruct future runs to use it directly.

After improving, rerun all tests—including baseline—into a new `iteration-<N+1>/` with `--previous-workspace` pointing to the previous round. Repeat until the user is satisfied, feedback is empty, or further edits yield diminishing returns.

## Blind Comparison (Optional)

When you need a more rigorous comparison between two versions, read [agents/comparator.md](agents/comparator.md) and [agents/analyzer.md](agents/analyzer.md). Pass both versions' outputs to an independent subagent without telling it which version came from which skill, have it judge quality, and analyze why one won. Human review is usually sufficient, so do not enable this by default.

## Description Optimization

A skill's `description` is its trigger entry point. After creating or improving a skill, you can proactively propose optimizing the description—but do not claim to have measured real runtime trigger rates.

1. Generate 20 trigger-evaluation queries: 8–10 that should trigger and 8–10 that should not. Queries should resemble real user inputs with concrete files, scenarios, abbreviations, colloquialisms, and incomplete details; negative cases should be near misses rather than obviously unrelated prompts.
2. Save them as JSON:

```json
[
  {"query": "What the user would say", "should_trigger": true},
  {"query": "Another input", "should_trigger": false}
]
```

3. Use [assets/eval_review.html](assets/eval_review.html) to let the user review and adjust: replace the placeholder evaluation data, skill name, and description placeholders in the template, write a temporary HTML file, and let the user open it in a browser.
4. Tron does not expose a scripted trigger simulator. You can approximate it using an independent subagent: give it only the skill catalog (`name` + `description`) and a single query, and ask which skill it would load without revealing the expected answer. Repeat each query 3 times and record the trigger rate. Label the results as an approximation, not real runtime data.
5. Rewrite the description based on failing examples, re-evaluate, and pick the version that performs better on held-out queries. Show the user the before/after diff before applying.

## Updating Existing Skills

When the user wants to modify an existing skill:

- Keep the original name and directory name; do not rename it to `-v2`.
- The installed location may be read-only. Copy the full directory into a user-writable workspace first, edit the copy, and deliver the result.
- Preserve still-valid rules when updating the artifact and change only what is needed; do not rewrite the whole file and drop validated constraints.
- If using the self-learning or skill-candidate workflow, submit the complete `files` and behavior checks according to the host protocol instead of overwriting the installation directory directly.
- Generated skills must not be named `skill-creator`; that name is reserved for the built-in skill.

## Delivery

When delivering a skill, provide:

- Complete skill directory or artifact file list.
- `SKILL.md` `name` and `description`.
- Test cases, actual run results, and anything left unverified.
- Installation or approval status; if not actually installed, clearly state "generated only, not installed".
- Any dependencies such as Python version, Node version, or external services.

To share a skill outside Tron, pack it into a `.skill` file:

```bash
python -m scripts.package_skill <path/to/skill-folder> [output-directory]
```

`.skill` is a ZIP archive preserving the skill directory name. Inside Tron, installation still goes through Skill Center's approval workflow—do not write `.skill` files directly into the registry directory.

## Reference Files

- [agents/grader.md](agents/grader.md): How to evaluate each check item and provide evidence.
- [agents/comparator.md](agents/comparator.md): How to run blind A/B comparisons.
- [agents/analyzer.md](agents/analyzer.md): How to analyze benchmark results and win/loss reasons.
- [references/schemas.md](references/schemas.md): Schemas for `evals.json`, `grading.json`, `benchmark.json`, etc.
- `scripts/quick_validate.py`: Validates skill structure and frontmatter; requires Python 3.9+ and PyYAML.
- `scripts/aggregate_benchmark.py`: Aggregates multiple runs into benchmark data.
- `scripts/package_skill.py`: Packs a skill directory into `.skill`.
- `eval-viewer/generate_review.py`: Generates output and benchmark review pages; `assets/eval_review.html` is used for description evaluation review.

Script paths are relative to this `SKILL.md`. Do not run them directly inside a read-only skill directory; copy them to the workspace first.
