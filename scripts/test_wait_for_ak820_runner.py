#!/usr/bin/env python3
"""Offline safety checks for the macOS runner retry decision."""
import unittest
from unittest.mock import patch

import wait_for_ak820_runner as runner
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

    def test_confirmed_retry_then_success(self):
        candidate_run = {"id": 4, "head_branch": "v1.2.3", "head_sha": "abc",
                         "event": "push", "status": "completed", "conclusion": "failure", "run_attempt": 1}
        success = {**candidate_run, "conclusion": "success", "run_attempt": 2}
        replies = [{"sha": "abc"}, {"workflow_runs": [candidate_run]},
                   {"jobs": [self.job]}, self.annotation,
                   {"status": "completed", "run_attempt": 1}, None,
                   {"workflow_runs": [success]}]
        with patch.dict("os.environ", {"RELEASE_TAG": "v1.2.3", "CANDIDATE_RUN_ID": ""}), \
             patch.object(runner, "api", side_effect=replies) as api, \
             patch.object(runner.time, "sleep"):
            self.assertEqual(runner.main(), 0)
        posts = [call for call in api.call_args_list if call.kwargs.get("post")]
        self.assertEqual(len(posts), 1)
        self.assertTrue(posts[0].args[0].endswith("/actions/jobs/9/rerun"))

    def test_ambiguous_retry_request_stops_without_second_post(self):
        candidate_run = {"id": 4, "head_branch": "v1.2.3", "head_sha": "abc",
                         "event": "push", "status": "completed", "conclusion": "failure", "run_attempt": 1}
        replies = [{"sha": "abc"}, {"workflow_runs": [candidate_run]},
                   {"jobs": [self.job]}, self.annotation,
                   {"status": "completed", "run_attempt": 1}, RuntimeError("timeout")]
        with patch.dict("os.environ", {"RELEASE_TAG": "v1.2.3", "CANDIDATE_RUN_ID": ""}), \
             patch.object(runner, "api", side_effect=replies) as api, \
             patch.object(runner.time, "sleep"), self.assertRaisesRegex(ValueError, "outcome is unknown"):
            runner.main()
        self.assertEqual(sum(bool(call.kwargs.get("post")) for call in api.call_args_list), 1)


if __name__ == "__main__":
    unittest.main()
