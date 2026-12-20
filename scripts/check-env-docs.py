"""Compare the configuration readers, Compose inputs and reference table."""
import re
from pathlib import Path

names = {"RUST_LOG"}  # EnvFilter::try_from_default_env()
for binary in ("api", "worker"):
    source = Path(f"crates/{binary}/src/config.rs").read_text()
    names.update(re.findall(r'(?:required|optional)\("([A-Z_0-9]+)"', source))
compose = Path("compose.self-host.yml").read_text()
names.update(re.findall(r"\${([A-Z_0-9]+):", compose))
documented = set(re.findall(r"^\| `([A-Z_0-9]+)` \|", Path("docs/self-hosting.md").read_text(), re.M))
if names != documented:
    raise SystemExit(f"Missing variables {names - documented}, stale variables {documented - names}")
