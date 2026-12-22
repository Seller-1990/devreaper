"""Offline checks using real Git messages and simulated GitHub API pages."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import check_contributions as check


def actor(login):
    return dict(name=login.title(), email=f"{login}@example.org", user=dict(id=f"ID_{login}", login=login))


ALICE = actor("alice")
BOB = actor("bob")
A = "Signed-off-by: Alice <alice@example.org>"
B = "Signed-off-by: Bob <bob@example.org>"
CO = "Co-authored-by: Bob <bob@example.org>"
HEAD = "a" * 40


def row(message="Subject\n\n" + A, people=(ALICE,), oid=HEAD):
    return {"commit": dict(oid=oid, message=message, authors=dict(nodes=people, totalCount=len(people)))}


def comment(person=ALICE, body=check.ACCEPT[0], edited=None):
    return dict(author=person["user"], body=body, lastEditedAt=edited,
                createdAt="2026-01-02T00:00:00Z", url="https://example.org/project/pull/1#issuecomment-3")


class SignatureTests(unittest.TestCase):
    def test_real_git_commit_and_amend(self):
        with tempfile.TemporaryDirectory() as tmp:
            env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
                       GIT_AUTHOR_NAME="Alice", GIT_AUTHOR_EMAIL="alice@example.org",
                       GIT_COMMITTER_NAME="Alice", GIT_COMMITTER_EMAIL="alice@example.org")

            def git(*args):
                return subprocess.check_output(["git", *args], cwd=tmp, env=env, text=True)

            git("init", "-q", "-b", "test")
            git("commit", "-q", "--allow-empty", "-m", "Unsigned")
            msg = git("log", "-1", "--format=%B")
            self.assertTrue(check.inspect_pr([row(msg)], [comment()])[0][check.DCO])
            git("commit", "--amend", "--no-edit", "--allow-empty", "-qs")
            msg = git("log", "-1", "--format=%B")
            self.assertFalse(check.inspect_pr([row(msg)], [comment()])[0][check.DCO])

    def test_signoff_must_be_matching_trailer_on_every_commit(self):
        for msg in ("No sign-off", A, f"Body\n\n{A}\n\nLater text", f"Intro\n\n{A}\n---\n\nMore",
                    "Subject\n\n" + B, "Subject\n\n" + A.replace("Alice", "Bob"),
                    "Subject\n\n" + A.replace("alice@", "bob@")):
            with self.subTest(msg=msg):
                problems, _ = check.inspect_pr([row(msg, oid="b"*40), row()], [comment()])
                self.assertEqual(len(problems[check.DCO]), 1)
                self.assertFalse(problems[check.CLA])

    def test_all_coauthors_sign_both(self):
        both = (ALICE, BOB)
        draft = f"Subject\n\n{CO}\n{A}"
        problems, _ = check.inspect_pr([row(draft, both)], [comment()])
        self.assertTrue(all(problems.values()))
        correct = row(draft + "\n" + B, both)
        problems, evidence = check.inspect_pr([correct, row()], [comment(), comment(BOB, check.ACCEPT[1])])
        self.assertFalse(any(problems.values()))
        self.assertEqual(len(evidence), 2)
        problems, _ = check.inspect_pr([row(draft)], [comment()])
        self.assertTrue(all(problems.values()))

    def test_only_own_new_exact_versioned_comment_counts(self):
        text = check.ACCEPT[0]
        for comments in ([], [comment(BOB)], [comment(body=text + " maybe")],
                         [comment(body=text.replace(check.VERSION, "v0.1"))],
                         [comment(edited="2026-01-03")], [comment(body="> " + text)],
                         [dict(comment(), author=None)], [dict(comment(), author={})]):
            with self.subTest(comments=comments):
                problems, evidence = check.inspect_pr([row()], comments)
                self.assertFalse(problems[check.DCO])
                self.assertTrue(problems[check.CLA])
                self.assertFalse(evidence)

    def test_account_identity_and_unlinked_email(self):
        renamed = dict(ALICE, user=dict(id="ID_alice", login="newlogin"))
        problems, _ = check.inspect_pr([row(people=[renamed])], [comment()])
        self.assertFalse(any(problems.values()))
        for user in (None, {"id": "DIFFERENT_ID", "login": "alice"}):
            problems, _ = check.inspect_pr([row(people=[dict(ALICE, user=user)])], [comment()])
            self.assertTrue(problems[check.CLA])

    def test_partial_author_response_rejected(self):
        partial = row()
        partial["commit"]["authors"]["totalCount"] = 101
        with self.assertRaises(ValueError):
            check.inspect_pr([partial], [comment()])

    def test_published_statements_match_the_checker(self):
        root = Path(__file__).resolve().parents[2]
        for i, filename in enumerate(["CONTRIBUTING.md", "CONTRIBUTING.zh-CN.md"]):
            for source in [filename, "CLA.md", ".github/PULL_REQUEST_TEMPLATE.md"]:
                self.assertIn(check.ACCEPT[i], (root / source).read_text(encoding="utf-8"))


class WorkflowTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.summary = Path(self.tmp.name) / "summary"
        env = patch.dict(os.environ, dict(PR_NUMBER="1", GITHUB_REPOSITORY="owner/project",
                         GITHUB_SERVER_URL="https://example.org", GITHUB_RUN_ID="42",
                         GITHUB_STEP_SUMMARY=str(self.summary), GITHUB_SHA="c"*40))
        env.start()
        self.addCleanup(env.stop)
        self.pr = dict(state="open", head=dict(sha=HEAD), base=dict(sha="c"*40), commits=2)
        self.final = self.pr
        self.lists = {"commits": [row(oid="b"*40), row()], "comments": [comment(BOB), comment()]}
        self.states = {}
        self.reads = 0

    def api(self, path, data=None):
        if path == "repos/owner/project/pulls/1":
            self.reads += 1
            return self.pr if self.reads == 1 else self.final
        if path == "graphql":
            key = "commits" if "commits(" in data["query"] else "comments"
            index = int(data["variables"]["cursor"] or 0)
            items = self.lists[key]
            info = dict(hasNextPage=index+1 < len(items), endCursor=str(index+1))
            page = dict(totalCount=len(items), nodes=items[index:index+1], pageInfo=info)
            return {"data": {"repository": {"pullRequest": {"headRefOid": HEAD, key: page}}}}
        self.assertEqual(path, "repos/owner/project/statuses/" + HEAD)
        self.states.setdefault(data["context"], []).append(data["state"])

    def run_check(self):
        with patch.object(check, "api", side_effect=self.api):
            return check.run()

    def test_pages_and_status_targets(self):
        self.assertEqual(self.run_check(), 0)
        self.assertEqual(self.states, {key: ["pending", "success"] for key in (check.DCO, check.CLA)})
        self.assertIn("issuecomment-3", self.summary.read_text())
        self.assertNotIn("alice@example.org", self.summary.read_text())

    def test_deleted_cla_fails_independently(self):
        self.lists["comments"].pop()
        self.assertEqual(self.run_check(), 1)
        self.assertEqual(self.states[check.DCO][-1], "success")
        self.assertEqual(self.states[check.CLA][-1], "failure")
        self.assertIn(check.ACCEPT[1], self.summary.read_text())

    def test_push_with_new_author(self):
        self.lists["commits"][0] = row("Unsigned", [BOB], "b"*40)
        self.lists["comments"].pop(0)
        self.assertEqual(self.run_check(), 1)
        self.assertTrue(all(states[-1] == "failure" for states in self.states.values()))

    def test_stale_or_incomplete_pr_cannot_pass(self):
        self.final = dict(self.pr, head=dict(sha="d"*40))
        with self.assertRaises(ValueError):
            self.run_check()
        self.assertNotIn("success", self.states[check.CLA])
        self.reads = 0
        self.pr["commits"] = 3
        with self.assertRaises(ValueError):
            self.run_check()
        self.assertNotIn("success", self.states[check.DCO])

    def test_closed_pr_is_skipped(self):
        self.pr["state"] = "closed"
        self.assertEqual(self.run_check(), 0)
        self.assertFalse(self.states)

    def test_partial_graphql_results_set_error_status(self):
        def partial(path, data=None):
            if path == "graphql":
                return {"data": {}, "errors": [{"message": "no access"}]}
            return self.api(path, data)

        with patch.object(check, "api", side_effect=partial), self.assertRaises(ValueError):
            check.run()
        self.assertEqual(self.states, {key: ["pending", "error"] for key in (check.DCO, check.CLA)})
