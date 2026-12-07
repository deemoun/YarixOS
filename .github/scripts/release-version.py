"""Choose a release version and stamp the workspace used to build the image."""
import json
import os
from pathlib import Path
import re
import subprocess
import tomllib

manifest = Path("Cargo.toml")
source = manifest.read_text()
base = tomllib.loads(source)["workspace"]["package"]["version"]
repo = os.environ["GITHUB_REPOSITORY"]
marker = f"<!-- yarixos-run:{os.environ['GITHUB_RUN_ID']} -->"
versions = {base, *subprocess.check_output(["git", "tag", "--list", "v*"], text=True).splitlines()}
pages = json.loads(subprocess.check_output([
    "gh", "api", "--paginate", "--slurp", f"repos/{repo}/releases?per_page=100"
]))
tag = None
for page in pages:
    for release in page:
        versions.add(release["tag_name"])
        if marker in (release["body"] or ""):
            if not release["draft"]:
                raise SystemExit("This run's release has already been published.")
            tag = release["tag_name"]

if tag is None:
    major, minor, patch = max(
        tuple(map(int, match.groups())) for value in versions
        if (match := re.fullmatch(r"v?(\d+)\.(\d+)\.(\d+)", value))
    )
    major, minor, patch = {
        "patch": (major, minor, patch + 1),
        "minor": (major, minor + 1, 0),
        "major": (major + 1, 0, 0),
    }[os.environ["BUMP"]]
    tag = f"v{major}.{minor}.{patch}"

version = tag.removeprefix("v")
source, changes = re.subn(
    r'(?m)^(\[workspace\.package\]\nversion = ")[^"]+(")$',
    lambda m: m[1] + version + m[2], source
)
if changes != 1:
    raise SystemExit("Could not stamp workspace.package.version")
manifest.write_text(source)
with open(os.environ["GITHUB_OUTPUT"], "a") as out:
    print(f"tag={tag}", file=out)
