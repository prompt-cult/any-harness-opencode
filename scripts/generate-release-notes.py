#!/usr/bin/env python3
"""Build a release body from GitHub's generated notes and shipped references."""

from __future__ import annotations

import json
import re
import subprocess
import sys


def gh(*args: str) -> dict:
    result = subprocess.run(
        ["gh", "api", *args], check=True, capture_output=True, text=True
    )
    return json.loads(result.stdout)


def main() -> int:
    if len(sys.argv) != 3:
        raise SystemExit("usage: generate-release-notes.py OWNER/REPO TAG")

    repository, tag = sys.argv[1:]
    generated = gh(
        "--method",
        "POST",
        f"repos/{repository}/releases/generate-notes",
        "-f",
        f"tag_name={tag}",
        "-f",
        f"target_commitish={tag}",
    )
    generated_body = generated["body"].strip()

    # GitHub includes the previous tag in its generated comparison link.
    comparison = re.search(
        rf"https://github\.com/{re.escape(repository)}/compare/([^\s]+?)\.\.\.{re.escape(tag)}",
        generated_body,
    )
    references: set[int] = set()
    if comparison:
        previous = comparison.group(1)
        compared = gh(f"repos/{repository}/compare/{previous}...{tag}")
        for commit in compared.get("commits", []):
            message = commit.get("commit", {}).get("message", "").splitlines()[0]
            references.update(int(number) for number in re.findall(r"(?<![\w])#(\d+)", message))

    for number in re.findall(
        rf"https://github\.com/{re.escape(repository)}/(?:issues|pull)/(\d+)",
        generated_body,
    ):
        references.add(int(number))

    if references:
        details = gh(
            "repos/{0}/issues/{1}".format(repository, number)
            for number in sorted(references)
        )
        body = generated_body + "\n\n## Referenced issues and pull requests\n"
        for issue in details:
            state = issue.get("state", "")
            if state == "closed" and "pull_request" in issue:
                state = "merged"
            title = issue.get("title", "")
            body += f"\n- {state}: #{issue['number']} {title}\n"
        print(body)
    else:
        print(generated_body)

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
