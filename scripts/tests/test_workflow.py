import json
import os
import re
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = (ROOT / ".github/workflows/repository.yml").read_text(encoding="utf-8")


def block(lines, marker):
    if lines.count(marker) != 1:
        raise ValueError(f"Expected one workflow block for {marker!r}")
    start = lines.index(marker) + 1
    indent = len(marker) - len(marker.lstrip())
    body = []
    for line in lines[start:]:
        if line.strip() and len(line) - len(line.lstrip()) <= indent:
            break
        body.append(line)
    return body


def job_lines(workflow, job):
    return block(block(workflow.splitlines(), "jobs:"), f"  {job}:")


def step_lines(job, marker):
    return block(block(job, "    steps:"), "      - " + marker)


def run_block(job, marker):
    step = step_lines(job_lines(WORKFLOW, job), marker)
    return textwrap.dedent("\n".join(block(step, "        run: |")))


class WorkflowSummaryTests(unittest.TestCase):
    def test_all_dependencies_must_succeed(self):
        for needs, clean in (
            ({"guardrails": {"result": "success"}}, True),
            ({"guardrails": {"result": "success"}, "product": {"result": "success"}}, True),
            ({"guardrails": {"result": "failure"}}, False),
            ({"guardrails": {"result": "cancelled"}}, False),
            ({"guardrails": {"result": "skipped"}}, False),
            ({"guardrails": {"result": "success"}, "product": {"result": "failure"}}, False),
            ({}, False),
        ):
            with self.subTest(needs=needs):
                result = subprocess.run(
                    ["bash", "-e", "-o", "pipefail", "-c", run_block("summary", "env:")],
                    env=os.environ | {"NEEDS": json.dumps(needs)}, capture_output=True, text=True,
                )
                self.assertEqual(result.returncode, 0 if clean else 1, result.stdout + result.stderr)
                self.assertEqual(result.stderr, "")
                for job, value in needs.items():
                    self.assertIn(f"{job}: {value['result']}", result.stdout)

    def test_malformed_summary_input_fails_closed(self):
        for needs in ("not-json", '{"guardrails": {}}'):
            with self.subTest(needs=needs):
                result = subprocess.run(
                    ["bash", "-e", "-o", "pipefail", "-c", run_block("summary", "env:")],
                    env=os.environ | {"NEEDS": needs}, capture_output=True, text=True,
                )
                self.assertNotEqual(result.returncode, 0)

    def assert_summary_wiring(self, workflow):
        summary = job_lines(workflow, "summary")
        self.assertIn("    if: always()", summary)
        dependencies = re.search(r"(?m)^    needs: *\[([^\]\n]+)\]$", "\n".join(summary))
        self.assertIsNotNone(dependencies, "summary must declare its dependencies")
        self.assertIn("guardrails", {name.strip() for name in dependencies[1].split(",")})
        step = step_lines(summary, "env:")
        self.assertIn("          NEEDS: ${{ toJSON(needs) }}", block(["        env:", *step], "        env:"))

    def test_summary_wiring(self):
        self.assert_summary_wiring(WORKFLOW)

    def test_invalid_summary_wiring(self):
        for original, replacement in (("if: always()", "# if: always()"), ("toJSON(needs)", "toJSON(github)")):
            with self.subTest(original=original), self.assertRaises(AssertionError):
                self.assert_summary_wiring(WORKFLOW.replace(original, replacement))

    def test_host_contract(self):
        data = json.loads((ROOT / ".github/main-protection.json").read_text())
        self.assertEqual(data["enforcement"], "active")
        self.assertEqual(data["target"], "branch")
        self.assertEqual(data["conditions"]["ref_name"], {"include": ["~DEFAULT_BRANCH"], "exclude": []})
        rules = {rule["type"]: rule.get("parameters", {}) for rule in data["rules"]}
        checks = rules["required_status_checks"]
        self.assertTrue(checks["strict_required_status_checks_policy"])
        self.assertIn("summary", {entry["context"] for entry in checks["required_status_checks"]})
        self.assertGreaterEqual(rules["pull_request"]["required_approving_review_count"], 1)
        self.assertTrue(rules["pull_request"]["require_last_push_approval"])
        self.assertEqual(data["bypass_actors"], [])

    def test_copy_managed_inventory_covers_template_surfaces(self):
        inventory = set((ROOT / ".agents/skills/template-upgrade/references/owned-files.txt").read_text().splitlines())
        expected = {
            "scripts/policy.py", "scripts/comment_ratchet.py",
            "scripts/tests/test_comments.py", "scripts/tests/test_text_policy.py", "scripts/tests/test_workflow.py",
            ".agents/skills/template-upgrade/references/migrations.md",
            ".agents/skills/template-upgrade/references/owned-files.txt",
        }
        for name in ("change-execution", "repository-quality", "sdlc-artifacts", "template-upgrade", "verification-map"):
            expected.update({f".agents/skills/{name}/SKILL.md", f".claude/skills/{name}"})
        self.assertTrue(expected.issubset(inventory), sorted(expected - inventory))
        self.assertTrue({"AGENTS.md", "intent.md", "spec.md", "scripts/text-policy.json", ".github/workflows/repository.yml"}.isdisjoint(inventory))


class WorkflowBaseTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        self.env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        self.git("init", "-q")
        (self.root / "file").write_text("baseline\n")
        self.git("add", ".")
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "commit", "-qm", "baseline")
        self.base = self.git("rev-parse", "HEAD")
        self.env_file = self.root / "environment"

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, env=self.env, text=True).strip()

    def resolve(self, event, push="", pr="", clean=True, expected=None):
        result = subprocess.run(
            ["bash", "-e", "-o", "pipefail", "-c", run_block("guardrails", "name: Resolve comparison base")],
            cwd=self.root, capture_output=True, text=True,
            env=self.env | {"EVENT": event, "PUSH_BASE": push, "PR_BASE": pr, "GITHUB_ENV": str(self.env_file)},
        )
        self.assertEqual(result.returncode, 0 if clean else 1, result.stdout + result.stderr)
        if clean:
            self.assertEqual(self.env_file.read_text(), f"BASE={expected}\n")
        else:
            self.assertIn("Unavailable comparison base", result.stderr)
            self.assertFalse(self.env_file.exists())

    def test_pull_request_uses_pr_base(self):
        self.resolve("pull_request", push="unavailable", pr=self.base, expected=self.base)

    def test_push_uses_previous_commit(self):
        self.resolve("push", push=self.base, pr="unavailable", expected=self.base)

    def test_initial_push_uses_empty_tree(self):
        self.resolve("push", push="0" * 40, expected="4b825dc642cb6eb9a060e54bf8d69288fbee4904")

    def test_missing_base_fails_closed(self):
        self.resolve("pull_request", push=self.base, clean=False)

    def test_unavailable_base_fails_closed(self):
        self.resolve("push", push="unavailable-base", clean=False)
