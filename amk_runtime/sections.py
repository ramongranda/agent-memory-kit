"""Select bounded Markdown excerpts and explicit wikilinks from legacy notes."""

import hashlib
import re
from pathlib import PurePosixPath


def sections(content):
    lines = content.splitlines()
    start = 0
    if lines and lines[0] == "---":
        start = next(
            (i + 1 for i, line in enumerate(lines[1:], 1) if line == "---"), len(lines)
        )
    title = "Introduction"
    first = start
    fenced = False
    for i in range(start, len(lines) + 1):
        line = lines[i] if i < len(lines) else ""
        heading = re.match(r"^#{1,6}\s+(.+)$", line) if not fenced else None
        if heading or i == len(lines):
            body = "\n".join(lines[first:i]).strip()
            if body:
                yield title, first + 1, body
            if heading:
                title = heading[1]
                first = i + 1
        if line.startswith(("```", "~~~")):
            fenced = not fenced


def passage(note, query):
    words = {w.casefold() for w in re.findall(r"\w+", query) if len(w) > 2}
    best = None
    for heading, start, body in sections(note):
        for offset, line in enumerate(body.splitlines()):
            if not line.strip():
                continue
            terms = set(re.findall(r"\w+", (heading + " " + line).casefold()))
            score = len(words & terms)
            if best is None or score > best[0]:
                best = (
                    score,
                    dict(section=heading, line=start + offset, text=line[:340]),
                )
    return best[1] if best else None


def reference(path):
    return "note-" + hashlib.sha256(path.encode()).hexdigest()[:20]


def neighbours(content):
    return {
        PurePosixPath(m.split("|")[0].split("#")[0]).stem.casefold()
        for m in re.findall(r"\[\[([^\]\n]+)\]\]", content)
    }
