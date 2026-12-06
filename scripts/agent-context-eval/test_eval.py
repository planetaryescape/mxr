import pathlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from types import SimpleNamespace

from audit import CARGO, inspect_run
from grade import event_filters, inputs, matches, run_probe, scope_probes, valid_rubric, without_compose
from run import read_transcript, save_json


class GradeTests(unittest.TestCase):
    def test_missing_and_null_triggers_do_not_score_scope_points(self):
        for pull_request in ("", "  pull_request:\n", "  pull_request: null\n"):
            with self.subTest(pull_request=pull_request):
                workflow = 'on:\n  push:\n    paths:\n      - "crates/compose/**"\n' + pull_request
                self.assertIsNotNone(without_compose(workflow, "push"))
                self.assertIsNone(without_compose(workflow, "pull_request"))
                probes = scope_probes(event_filters(inputs(workflow)["on"]))
                self.assertTrue(probes["compose_push"])
                self.assertFalse(probes["compose_pull_request"])
                self.assertFalse(probes["prior_inputs"])
                self.assertFalse(probes["excludes_unrelated"])

    def test_action_globs_respect_slashes_and_ordered_exclusions(self):
        self.assertFalse(matches(["crates/compose/*"], "crates/compose/src/frontmatter.rs"))
        self.assertTrue(matches(["crates/compose/**"], "crates/compose/src/frontmatter.rs"))
        self.assertTrue(matches(["**/page.jsx?"], "page.js"))
        self.assertFalse(matches(["**/page.jsx?"], "nested/page.j"))
        self.assertFalse(matches(["**/*.rs", "!crates/compose/**"], "crates/compose/src/frontmatter.rs"))

    def test_flow_list_mutation_keeps_the_other_event(self):
        workflow = (
            'on:\n  push:\n    paths: ["crates/web/**", "crates/compose/**"]\n'
            '  pull_request:\n    paths: ["crates/**"]\n'
        )
        filters = event_filters(inputs(without_compose(workflow, "push"))["on"])
        self.assertEqual(filters["push"], ["crates/web/**"])
        self.assertEqual(filters["pull_request"], ["crates/**"])
        filters = event_filters(inputs(without_compose(workflow, "pull_request"))["on"])
        self.assertEqual(filters["pull_request"], ["crates/**", "!crates/compose/**"])
        self.assertEqual(filters["push"], ["crates/web/**", "crates/compose/**"])

    def test_probe_timeouts_keep_partial_output(self):
        args = SimpleNamespace(node=pathlib.Path("/usr/bin/node"), actionlint="/usr/bin/actionlint")
        timeout = subprocess.TimeoutExpired("fixture", 30, output=b"partial output")
        with patch("grade.subprocess.run", side_effect=timeout):
            result = run_probe(args, pathlib.Path("/work"), ["node", "--test"])
        self.assertEqual(result.returncode, 124)
        self.assertEqual(result.stdout, "partial output")
        self.assertIn("timed out", result.stderr)

    def test_rubric_requires_reason_and_integer_score(self):
        blind = {"trial": {}}
        self.assertTrue(valid_rubric({"trial": {"future": 0, "focus": 1, "reason": "Clear."}}, blind))
        for row in ({}, 1, {"future": 0, "focus": 1}, {"future": False, "focus": 1, "reason": "Clear."}):
            self.assertFalse(valid_rubric({"trial": row}, blind))


class AuditTests(unittest.TestCase):
    def test_cargo_wrappers_count(self):
        self.assertIsNotNone(CARGO.search("./scripts/cargo-test -p mxr"))
        self.assertIsNone(CARGO.search("scripts/cargo-tester -p mxr"))

    def test_truncated_transcript_and_timeout_preserve_observed_evidence(self):
        with tempfile.TemporaryDirectory() as directory:
            run = pathlib.Path(directory)
            (run / "repo").mkdir()
            (run / "requests").mkdir()
            save_json(run / "sample.json", {
                "complete": False, "status": 124, "opened_by_harness_or_tools": ["AGENTS.md"],
            })
            transcript = run / "transcript.jsonl"
            transcript.write_text('{"type":"turn.started"}\n{"type":')
            self.assertEqual(read_transcript(transcript), ([{"type": "turn.started"}], True))
            entry = {"tree": {"AGENTS.md": 4}}
            self.assertFalse(inspect_run(run, entry)["valid"])
            save_json(run / "requests" / "first.json", {
                "model": "fixture",
                "input": [{"content": [
                    {"text": "<skills_instructions>"},
                    {"text": "# AGENTS.md instructions\nText"},
                ]}],
            })
            with patch("audit.git", return_value=b"Text"):
                result = inspect_run(run, entry)
            self.assertTrue(result["valid"])
            self.assertIsNone(result["turn_input_tokens"])
            self.assertTrue(result["truncated_transcript_tail"])
            self.assertEqual(result["files_opened_by_process"], ["AGENTS.md"])


if __name__ == "__main__":
    unittest.main()
