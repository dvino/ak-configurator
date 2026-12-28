#!/usr/bin/env python3
"""Wait for a tagged candidate and retry only a confirmed runner allocation failure."""

import json
import os
import re
import subprocess
import sys
import time

REPO = "dvino/ak-configurator"
WORKFLOW = "ak820-release.yml"
TARGET = "Build and test all six targets / Build (macos-arm64)"
NO_RUNNER = "The job was not acquired by Runner of type hosted even after multiple attempts"
TAG_RE = re.compile(r"v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z][0-9A-Za-z.-]*)?")
WAIT_SECONDS = 60
MAX_SECONDS = 5 * 3600 + 45 * 60
MAX_RETRIES = 8


def api(path, *, post=False):
    command = ["gh", "api", "--method", "POST" if post else "GET", path]
    try:
        result = subprocess.run(command, capture_output=True, text=True, timeout=45)
    except subprocess.TimeoutExpired as exc:
        raise RuntimeError("GitHub API request timed out") from exc
    if result.returncode:
        raise RuntimeError("GitHub API request failed")
    return json.loads(result.stdout) if result.stdout.strip() else None


def candidate(runs, tag, sha, requested_id):
    matching = [r for r in runs if r.get("head_branch") == tag and
                r.get("head_sha") == sha and r.get("event") == "push" and
                (not requested_id or r.get("id") == requested_id)]
    if len(matching) > 1:
        raise ValueError("More than one candidate matches; specify the run ID")
    return matching[0] if matching else None


def allocation_failure(jobs, annotations):
    # Unknown, neutral or unfinished conclusions are not evidence of success.
    failures = [j for j in jobs if j.get("conclusion") not in {"success", "skipped"}]
    if len(failures) != 1:
        return None
    job = failures[0]
    if (job.get("name") != TARGET or job.get("conclusion") != "cancelled" or
            job.get("runner_id") not in (0, None) or job.get("runner_name") or job.get("steps")):
        return None
    if not any(a.get("message") == NO_RUNNER for a in annotations):
        return None
    return job.get("id") if isinstance(job.get("id"), int) and job["id"] > 0 else None


def main():
    tag = os.environ.get("RELEASE_TAG", "")
    raw_id = os.environ.get("CANDIDATE_RUN_ID", "")
    if not TAG_RE.fullmatch(tag) or (raw_id and not re.fullmatch(r"[1-9][0-9]*", raw_id)):
        raise ValueError("Invalid tag or candidate run ID")
    requested_id = int(raw_id) if raw_id else None
    deadline = time.monotonic() + MAX_SECONDS
    sha = None
    last_retry = None
    retries = 0
    while time.monotonic() < deadline:
        try:
            if sha is None:
                sha = api(f"repos/{REPO}/commits/{tag}")["sha"]
            data = api(f"repos/{REPO}/actions/workflows/{WORKFLOW}/runs?event=push&head_sha={sha}&per_page=100")
            if data.get("total_count", 0) > 100:
                raise ValueError("Too many candidate runs to choose safely")
            run = candidate(data["workflow_runs"], tag, sha, requested_id)
            if run is None:
                print("Waiting for the matching tagged candidate", flush=True)
            elif run.get("status") != "completed":
                print(f"Candidate {run['id']} attempt {run['run_attempt']}: {run['status']}", flush=True)
            elif run.get("conclusion") == "success":
                print(f"Candidate {run['id']} succeeded", flush=True)
                return 0
            else:
                run_id, attempt = run["id"], run["run_attempt"]
                data = api(f"repos/{REPO}/actions/runs/{run_id}/attempts/{attempt}/jobs?per_page=100")
                if data.get("total_count", 0) > 100:
                    raise ValueError("Too many jobs to inspect safely")
                jobs = data["jobs"]
                suspect = [j for j in jobs if j.get("name") == TARGET and j.get("conclusion") == "cancelled"]
                if len(suspect) != 1:
                    raise ValueError("Candidate failed for a reason requiring inspection")
                annotations = api(f"repos/{REPO}/check-runs/{suspect[0]['id']}/annotations?per_page=100")
                job_id = allocation_failure(jobs, annotations)
                if job_id is None:
                    raise ValueError("Failure is not an isolated confirmed runner allocation failure")
                if retries >= MAX_RETRIES:
                    raise ValueError("Runner retry limit reached")
                if last_retry != attempt:
                    delay = min(60 * (2 ** retries), 900)
                    if time.monotonic() + delay >= deadline:
                        break
                    print(f"Runner unavailable; waiting {delay}s before retrying job {job_id}", flush=True)
                    time.sleep(delay)
                    fresh = api(f"repos/{REPO}/actions/runs/{run_id}")
                    if fresh.get("status") != "completed" or fresh.get("run_attempt") != attempt:
                        continue
                    # A timed-out POST is ambiguous: stop rather than issue it again.
                    last_retry = attempt
                    try:
                        api(f"repos/{REPO}/actions/jobs/{job_id}/rerun", post=True)
                    except RuntimeError as exc:
                        raise ValueError("Retry request outcome is unknown; inspect the run") from exc
                    retries += 1
                    print(f"Requested retry of job {job_id}; dependent verification may rerun", flush=True)
        except RuntimeError as exc:
            print(f"{exc}; waiting before reconnecting", flush=True)
        time.sleep(WAIT_SECONDS)
    raise TimeoutError("Runner wait window elapsed; restart the watcher if needed")


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, KeyError, TimeoutError, RuntimeError, json.JSONDecodeError) as exc:
        print(f"Runner wait stopped: {exc}", file=sys.stderr)
        sys.exit(1)
