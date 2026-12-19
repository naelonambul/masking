# SDLC project template

A lean SDLC template tailored for GPT-6.3 Astra agentic workflows.

An explicit scoped request authorizes work within that scope; [AGENTS.md](AGENTS.md) defines the decision boundaries. Edit [intent.md](intent.md) and [spec.md](spec.md) as agreed outcomes and requirements evolve. Record material choices in [DECISIONS.md](DECISIONS.md) and summarize evidence, remaining risks and rollback in the pull request.

Run the guardrails from the repository root with intended additions and removals staged and BASE set to the pre-change comparison commit. They inspect tracked working-tree content and index paths/modes, not human approval. Re-run against the final proposed tree.

```sh
python3 scripts/policy.py
python3 scripts/comment_ratchet.py --base "$BASE"
python3 -m unittest discover -s scripts/tests -p 'test_*.py'
```

Adopters maintain their own product checks. See [host setup](docs/host-setup.md), [template upgrades](.agents/skills/template-upgrade/SKILL.md), [review guidance](REVIEW.md) and [attribution](docs/attribution.md).
