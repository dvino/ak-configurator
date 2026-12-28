#!/usr/bin/env python3
"""Offline safety checks for the macOS runner retry decision."""
import unittest

from wait_for_ak820_runner import NO_RUNNER, TARGET, allocation_failure, candidate


class RunnerWaitTests(unittest.TestCase):
    def setUp(self):
        self.job = {"id": 9, "name": TARGET, "conclusion": "cancelled",
                    "runner_id": 0, "runner_name": "", "steps": []}
        self.annotation = [{"message": NO_RUNNER}]

    def test_confirmed_allocation_failure(self):
        self.assertEqual(allocation_failure([self.job], self.annotation), 9)

    def test_manual_cancel_or_started_job_is_not_retried(self):
        self.assertIsNone(allocation_failure([self.job], []))
        self.assertIsNone(allocation_failure([{**self.job, "runner_id": 1}], self.annotation))
        self.assertIsNone(allocation_failure([{**self.job, "steps": [{"name": "checkout"}]}], self.annotation))

    def test_other_failure_is_not_retried(self):
        other = {"id": 10, "name": "Build (windows)", "conclusion": "failure"}
        self.assertIsNone(allocation_failure([self.job, other], self.annotation))
        for conclusion in ("action_required", "stale", "neutral", None):
            self.assertIsNone(allocation_failure([self.job, {**other, "conclusion": conclusion}], self.annotation))

    def test_candidate_requires_exact_tag_commit_and_push(self):
        good = {"id": 4, "head_branch": "v1.2.3", "head_sha": "abc", "event": "push"}
        wrong = {**good, "id": 5, "event": "workflow_dispatch"}
        self.assertEqual(candidate([good, wrong], "v1.2.3", "abc", None), good)
        self.assertIsNone(candidate([wrong], "v1.2.3", "abc", None))
        with self.assertRaises(ValueError):
            candidate([good, {**good, "id": 6}], "v1.2.3", "abc", None)


if __name__ == "__main__":
    unittest.main()
