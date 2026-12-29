"""Regression cases for Markdown line citations and scope-limited wikilinks."""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "amk_runtime"))
from sections import neighbours, passage, sections

body = "---\ntitle: guide\n---\n# Notes\n\nIntro.\n## Details\n\n\nSelected anchor.\n"
hit = passage(body, "anchor")
assert hit["line"] == 10 and hit["section"] == "Details"
assert body.splitlines()[hit["line"] - 1] == hit["text"]
assert list(sections(body))[-1] == ("Details", 10, "Selected anchor.")
assert passage(body, "unrelated", require_overlap=True) is None
allowed = {
    "Projects/A/intro.md",
    "Projects/A/notes/guide.md",
    "Projects/A/imports/guide.md",
}
assert neighbours("[[guide]] [[../B/private]]", "Projects/A/intro.md", allowed) == []
assert neighbours("[[guide|Guide]]", "Projects/A/notes/index.md", allowed) == [
    "Projects/A/notes/guide.md"
]
print("PASS cited lines, bounded sections and authorized wikilinks")
