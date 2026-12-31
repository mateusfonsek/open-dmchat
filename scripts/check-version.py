"""Check that everything naming the released version agrees with Cargo.toml.

Pass a tag to check that it is this version's tag.
"""
import re
import sys
from pathlib import Path

version = re.search(r'^version = "(.+)"', Path("Cargo.toml").read_text(), re.M)[1]
found = {
    "compose.self-host.yml": re.findall(
        r"DMCHAT_VERSION:-([^}]+)}", Path("compose.self-host.yml").read_text()
    ),
    "docs/install.md": re.findall(
        r"open-dmchat/v([0-9][0-9.]*[0-9])", Path("docs/install.md").read_text()
    ),
    "docs/install.pt-BR.md": re.findall(
        r"open-dmchat/v([0-9][0-9.]*[0-9])", Path("docs/install.pt-BR.md").read_text()
    ),
    "README.md": re.findall(
        r"open-dmchat/v([0-9][0-9.]*[0-9])", Path("README.md").read_text()
    ),
    "README.pt-BR.md": re.findall(
        r"open-dmchat/v([0-9][0-9.]*[0-9])", Path("README.pt-BR.md").read_text()
    ),
    "CHANGELOG.md": re.findall(r"^## (\d\S*)", Path("CHANGELOG.md").read_text(), re.M)[:1],
}
wrong = {file: seen for file, seen in found.items() if set(seen) != {version}}
if wrong:
    raise SystemExit(f"Cargo.toml says {version}, but: {wrong}")
if len(sys.argv) > 1 and sys.argv[1] != f"v{version}":
    raise SystemExit(f"Tag {sys.argv[1]} is not v{version}")
print(version)
