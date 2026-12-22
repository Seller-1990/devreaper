"""Check GitHub's PR metadata only. Never run or fetch the proposed tree."""

import json
import os
import re
import subprocess
import sys
from contextlib import suppress
from pathlib import Path

DCO = "DevReaper/DCO"
CLA = "DevReaper/CLA"
VERSION = "v1.0"
CHECK_ERRORS = (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError)
ACCEPT = (
    f"I agree to the DevReaper CLA {VERSION} for my contributions to this pull request.",
    f"我同意 DevReaper CLA {VERSION}，并将其适用于我在此 PR 中的贡献。",
)

# GitHub resolves both the primary Git author and Co-authored-by trailers to
# accounts. Git email or display name alone is not proof of CLA acceptance.
COMMITS = """commits(first: 50, after: $cursor) {
    totalCount pageInfo { endCursor hasNextPage }
    nodes { commit { oid message authors(first: 100) {
        totalCount nodes { name email user { id login } }
    } } }
}"""
COMMENTS = """comments(first: 100, after: $cursor) {
    totalCount pageInfo { endCursor hasNextPage }
    nodes { body lastEditedAt createdAt url author { ... on User { id } } }
}"""


def api(endpoint, data=None):
    cmd = ["gh", "api", endpoint]
    if data is not None:
        cmd.extend(["--method", "POST", "--input", "-"])
    result = subprocess.run(
        cmd, input=json.dumps(data) if data is not None else None,
        capture_output=True, encoding="utf-8", check=True, timeout=60,
    )
    return json.loads(result.stdout)


def pages(repo, number, head, field):
    owner, name = repo.split("/")
    key = field.split("(")[0]
    query = """query($owner:String!, $name:String!, $number:Int!, $cursor:String) {
      repository(owner:$owner, name:$name) {
        pullRequest(number:$number) { headRefOid """ + field + """ }
      }
    }"""
    variables = dict(owner=owner, name=name, number=number, cursor=None)
    rows = []
    while True:
        result = api("graphql", {"query": query, "variables": variables})
        if result.get("errors"):
            raise ValueError("GitHub returned incomplete metadata")
        pr = result["data"]["repository"]["pullRequest"]
        if pr["headRefOid"] != head:
            raise ValueError("PR changed while reading")
        batch = pr[key]
        rows.extend(batch["nodes"])
        info = batch["pageInfo"]
        if not info["hasNextPage"]:
            if len(rows) != batch["totalCount"]:
                raise ValueError("Incomplete page list")
            return rows
        if not info["endCursor"] or info["endCursor"] == variables["cursor"]:
            raise ValueError("Invalid cursor")
        variables["cursor"] = info["endCursor"]


def trailers(message):
    parsed = subprocess.run(
        ["git", "interpret-trailers", "--parse", "--no-divider"],
        input=message, capture_output=True, encoding="utf-8", check=True, timeout=10,
    ).stdout
    values = {"signed-off-by": set(), "co-authored-by": set()}
    for line in parsed.split("\n"):
        key, _, value = line.partition(":")
        key = key.lower()
        if key in values:
            values[key].add(value.strip())
    return values["signed-off-by"], values["co-authored-by"]


def inspect_pr(commits, comments):
    failures = {DCO: [], CLA: []}
    authors = {}
    for row in commits:
        commit = row["commit"]
        short = commit["oid"][:12]
        group = commit["authors"]
        people = group["nodes"]
        if not people or len(people) != group["totalCount"]:
            raise ValueError("Incomplete author list")
        signed, coauthors = trailers(commit["message"])
        identities = []
        for person in people:
            name, email = person["name"], person["email"]
            identity = f"{name} <{email}>"
            identities.append(identity)
            user = person["user"]
            if not user or not user["id"] or not re.fullmatch(r"[a-zA-Z0-9_-]+", user["login"]):
                failures[CLA].append(f"`{short}` — link the author email to a GitHub user account.")
            else:
                authors[user["id"]] = user["login"]
            if (not (name or "").strip() or not re.fullmatch(r"[^<>\s@]+@[^<>\s@]+", email or "")
                    or identity not in signed):
                failures[DCO].append(f"`{short}` — missing or mismatched author sign-off.")
        if not coauthors.issubset(identities):
            for check in failures:
                failures[check].append(f"`{short}` — unrecognized Co-authored-by trailer.")

    accepted = {}
    for comment in comments:
        uid = (comment["author"] or {}).get("id")
        if uid in authors and comment["lastEditedAt"] is None and comment["body"].strip() in ACCEPT:
            accepted.setdefault(uid, comment)
    evidence = []
    for uid, login in authors.items():
        if uid not in accepted:
            failures[CLA].append(f"@{login} — add a new CLA comment on this PR.")
        else:
            record = accepted[uid]
            evidence.append(f"[@{login}]({record['url']}) · `{uid}` · {record['createdAt']}")
    return failures, evidence


def report(failures, evidence, project, revision, number, head):
    source = f"{project}/blob/{revision}"
    lines = [
        f"## [{os.environ['GITHUB_REPOSITORY']}#{number}]({project}/pull/{number}) · `{head}`",
        f"[DCO 1.1]({source}/DCO) · [CLA {VERSION}]({source}/CLA.md) · "
        f"[Instructions]({source}/CONTRIBUTING.md) · [中文指南]({source}/CONTRIBUTING.zh-CN.md)",
    ]
    for check, problems in failures.items():
        lines.append(f"\n### {check} — " + ("Action required" if problems else "Passed"))
        lines.extend(f"- {issue}" for issue in problems[:50])
        if len(problems) > 50:
            lines.append(f"- {len(problems)-50} more. Fix these first, then recheck.")
    if failures[DCO]:
        lines.append("\nUse `git commit -s` for your own changes. Each co-author must sign for themselves.")
    if failures[CLA]:
        lines.append("\nAfter reading the CLA, each author who agrees should post one line below "
                     "as a new, separate PR comment from their own account. Do not edit a prior comment.")
        lines.extend(f"\n`{text}`" for text in ACCEPT)
    if evidence:
        lines.append("\n### CLA records")
        lines.extend("- " + item for item in evidence)
    Path(os.environ["GITHUB_STEP_SUMMARY"]).write_text("\n".join(lines) + "\n", encoding="utf-8")


def verify(repo, number, pr):
    head = pr["head"]["sha"]
    commits = pages(repo, number, head, COMMITS)
    ids = {row["commit"]["oid"] for row in commits}
    if head not in ids or len(ids) != len(commits) or len(ids) != pr["commits"]:
        raise ValueError("Incomplete PR commit list")
    comments = pages(repo, number, head, COMMENTS)
    failures, evidence = inspect_pr(commits, comments)
    latest = api(f"repos/{repo}/pulls/{number}")
    if latest["state"] != "open" or latest["head"]["sha"] != head or latest["base"]["sha"] != pr["base"]["sha"]:
        raise ValueError("PR changed during the check")
    return failures, evidence


def run():
    number = int(os.environ["PR_NUMBER"])
    repo = os.environ["GITHUB_REPOSITORY"]
    project = f"{os.environ['GITHUB_SERVER_URL']}/{repo}"
    run_url = f"{project}/actions/runs/{os.environ['GITHUB_RUN_ID']}"
    pr = api(f"repos/{repo}/pulls/{number}")
    if pr["state"] != "open":
        return 0
    head = pr["head"]["sha"]

    def post(check, state, description):
        api(f"repos/{repo}/statuses/{head}", dict(
            context=check, state=state, description=description, target_url=run_url,
        ))

    try:
        for check in (DCO, CLA):
            post(check, "pending", "Checking contribution records")
        failures, evidence = verify(repo, number, pr)
        report(failures, evidence, project, os.environ["GITHUB_SHA"], number, head)
        for check, problems in failures.items():
            if problems:
                hint = "Check Signed-off-by trailers" if check == DCO else f"Confirm CLA {VERSION} in a new PR comment"
                post(check, "failure", f"{hint}. See Details for instructions.")
            else:
                post(check, "success", "All authors signed off" if check == DCO else f"All authors accepted CLA {VERSION}")
    except CHECK_ERRORS:
        for check in (DCO, CLA):
            with suppress(*CHECK_ERRORS):
                post(check, "error", "Verification incomplete. Retry the latest PR check.")
        raise
    return int(any(failures.values()))


if __name__ == "__main__":
    try:
        sys.exit(run())
    except CHECK_ERRORS as error:
        # Do not echo API responses, raw commit messages or comments into Actions.
        print(f"::error::Verification incomplete ({type(error).__name__}). Check GitHub permissions and retry the current PR.")
        sys.exit(1)
