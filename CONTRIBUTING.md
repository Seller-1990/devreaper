# Contributing to DevReaper

[简体中文](CONTRIBUTING.zh-CN.md) · [README](README.md) · [DCO 1.1](DCO) · [CLA v1.0](CLA.md)

Bug reports and questions need no signature. For a bug, include the OS, DevReaper version, steps to reproduce and expected result. Remove private paths, session IDs, tokens and console login URLs.

**Every pull request (PR), including documentation, needs two records.** Each author signs off on each of their commits and accepts the CLA once per PR. The CLA lets the project owner ship your contributions under both the AGPL and separate commercial terms, including closed-source versions. You keep your copyright. Read both documents before signing.

## 1. Prepare and test

Make one focused change on a topic branch. Use disposable directories for tests involving cleanup. Never test deletion on real user files. Describe how you verified the change and disclose any third-party code, assets, license terms or restrictions. If your employer owns the work, confirm your authority under the [CLA](CLA.md#parties-and-scope) first.

For Rust changes, use stable Rust and Cargo.

```sh
cargo fmt --all --check
cargo test --locked
```

For UI changes, [build and test with Node.js 24](docs/usage.md#working-on-the-ui) and include the regenerated `src/mcp/monitor.html`. Show before and after screenshots for visible changes. Keep English and Chinese documentation in sync.

## 2. Sign each commit

The [Developer Certificate of Origin 1.1](DCO) records that you have the right to submit the work under the project's open-source license. The sign-off and your contact details become part of the public history. Use a GitHub-linked email, including your exact GitHub-provided `noreply` address if you prefer. Check your identity before committing staged changes.

```sh
git var GIT_AUTHOR_IDENT
git var GIT_COMMITTER_IDENT
git commit -s -m "Describe the change"
git log -1 --format=full
```

Lowercase `-s` adds the committer's `Signed-off-by: Name <email>` trailer. The name and email must match the author on the commit. A GPG or SSH signature (`-S`) alone does not supply this statement. For joint work include each `Co-authored-by` trailer and that person's own matching sign-off, supplied with their consent. Never sign on behalf of someone else.

## 3. Accept the CLA on the PR

Read the [DevReaper Contributor License Agreement v1.0](CLA.md). After opening the PR, each author and co-author who agrees must post the following **as a new, standalone comment** in the PR's Conversation tab, using the GitHub account linked to their commit email.

```text
I agree to the DevReaper CLA v1.0 for my contributions to this pull request.
```

Either [language in the agreement](CLA.md#authority-and-acceptance) works. Use the exact sentence without quotes, code fences or other text. The PR description, a checkbox, an edited comment or a code review reply does not count. Keep the comment in place. New commits by the same author on this PR are covered. A new author, PR or agreement version needs a separate acceptance.

## 4. Resolve a failed check

| Status | What to check |
| --- | --- |
| `DevReaper/DCO` | Open **Details** for the affected commit IDs. Compare each author and co-author with the sign-offs at the end of that message. |
| `DevReaper/CLA` | Check account linkage and have each missing signer post a fresh acceptance. Deleting or editing a signature triggers another check. |
| Pending or unavailable | Check the latest **Contribution signatures** run. An incomplete response or a changing PR cannot pass. After the head settles, rerun the workflow if needed. |

If **only your own latest commit** is missing its sign-off and your Git identity matches the author, use `git commit --amend --no-edit -s` with no unrelated changes staged. For older commits, edit your own commits during an interactive rebase. Coordinate with collaborators before rewriting published history. Push a rewritten personal topic branch with `git push --force-with-lease`. Ask other authors to fix their own commits.

Checks include merge commits and automated changes. An unlinked or bot identity cannot give individual consent through this flow. Contact [the maintainer](mailto:shy3130@qq.com) about ownership or account issues before submitting. Do not replace someone else's authorship to pass a check.

## For maintainers

1. Put [the workflow](.github/workflows/contributions.yml), its [checker](.github/scripts/check_contributions.py) and the agreements on the upstream default branch. Enable GitHub Actions. The workflow uses the built-in token and reads PR metadata without running PR code. It needs read access to contents and pull requests, and write access to commit statuses.
2. Let a test PR produce both statuses. Under **Settings → Rules → Rulesets**, require pull requests and the **`DevReaper/DCO`** and **`DevReaper/CLA`** status checks on the protected branch. Select GitHub Actions as the expected source when available. Until the rule is active, failed checks report problems but may not block merging.
3. Review the PR authors, ownership and third-party permissions. These checks validate declarations and account matches. They cannot prove authorship or employer authority. Preserve the agreement revision, PR, author IDs, acceptance comments, timestamps and reviewed commit IDs before merging. The run summary links to the evidence. Actions logs have limited retention.
4. Change the agreement version and acceptance text together for new terms. Update both guides, the PR template and the checker. Recheck open PRs. Test locally with `python3 -I -B -m unittest discover -s .github/scripts`.
